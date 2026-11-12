mod support;

use baozi_core::FormatId;
use baozi_import::{
    CapabilityStatus, CauseOwner, CompiledOptions, ConformancePolicy, ConformedTextInput,
    DetectionOutcome, DetectionResult, DetectionScope, DiagnosticByteRange, DiagnosticCode,
    DiagnosticSeverity, Format, FormatCapability, FormatDescriptor, FormatEncoding,
    FormatFailureEvidenceProducer, ImportCause, ImportConfigOverlay, ImportDimension,
    ImportFailure, ImportLossDisposition, ImportLossKind, ImportOperationControl, ImportPlan,
    ImportReport, ImportRequest, ImportRequestLayer, ImportResult, LedgerCause, LossPolicy,
    NoFormatOptions, OptionCompileError, OptionCompileLimits, ParseContext, ParseResult,
    ReadConfidence, ReadHint, RegistryBuildLimits, RegistryBuildScope, RegistryBuilder,
    ResourceLimits, ResourceLimitsOverlay, ScopeAbortCause, TextBomPolicy,
    TextConformanceViolationKind, TextControlPolicy, TextDecodingMode, TextHardCaps,
    TextInputOptions, TextInputRecoveryTracker, TextLexicalMode, TextNewline, TextProfile,
    TextSourceEncoding,
};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const SOURCE: &str = "scene.text";
const FORMAT_ID: &str = "dev.baozi.test.text-input-conformance";
const FORMAT_FAILURE_CODE: &str = "test.text_conformance_violation";
const INVALID_UTF8_REPLACEMENT_CODE: &str = "test.invalid_utf8_replaced";
const ACCEPTED_BOM_CODE: &str = "test.accepted_bom";
#[derive(Debug, Clone, Copy)]
struct ExpectedReplacement {
    raw_start: u64,
    raw_end: u64,
    decoded_start: usize,
    decoded_end: usize,
}

#[derive(Debug, Clone, Copy)]
struct ExpectedLine {
    text: &'static str,
    raw_start: u64,
    raw_end: u64,
    raw_record_end: u64,
    decoded_start: usize,
    decoded_end: usize,
    decoded_record_end: usize,
    newline: Option<TextNewline>,
    replacement_count: usize,
}

#[derive(Debug, Clone, Copy)]
struct ExpectedAccepted {
    text: &'static str,
    bom: Option<(u64, u64, bool)>,
    lines: &'static [ExpectedLine],
    replacements: &'static [ExpectedReplacement],
}

#[derive(Debug, Clone, Copy)]
struct ExpectedRecord {
    text: &'static str,
    raw_start: u64,
    raw_end: u64,
    raw_record_end: u64,
    newline: Option<TextNewline>,
}

#[derive(Debug, Clone, Copy)]
enum RecoveryProtocolViolation {
    ReplacementBeforeBom,
    BomTwice,
    ReplacementTwice,
}

#[derive(Debug, Clone, Copy)]
enum ParserBehavior {
    ExpectAccepted {
        options: TextInputOptions,
        expected: ExpectedAccepted,
    },
    ExpectRejected {
        options: TextInputOptions,
        expected_kind: TextConformanceViolationKind,
        expected_range: Option<(u64, u64)>,
    },
    PropagateScopeFailure {
        options: TextInputOptions,
    },
    LeaveReplacementUnclassified {
        options: TextInputOptions,
    },
    LeaveBomDiagnosticUnclassified {
        options: TextInputOptions,
    },
    ClassifyReplacementOutOfOrder {
        options: TextInputOptions,
    },
    ExpectSourceRangeContractFailure {
        options: TextInputOptions,
    },
    CallbackFailureWithPendingObligations {
        options: TextInputOptions,
    },
    ExpectRecoveryProtocolFailure {
        options: TextInputOptions,
        violation: RecoveryProtocolViolation,
    },
    ExpectAcceptedShape {
        options: TextInputOptions,
        line_count: usize,
        replacement_count: usize,
    },
    ExpectRecordCursor {
        options: TextInputOptions,
        expected: &'static [ExpectedRecord],
        expected_raw_offset: u64,
        expect_exhausted: bool,
    },
    ExerciseRecordCursorTransactions {
        options: TextInputOptions,
    },
    ExpectRecordCursorRecoveries {
        options: TextInputOptions,
        record_count: usize,
    },
    ExpectRecordCursorRejected {
        options: TextInputOptions,
        expected_kind: TextConformanceViolationKind,
    },
    PropagateRecordCursorFailure {
        options: TextInputOptions,
    },
}

struct TextInputImporter {
    descriptor: FormatDescriptor,
    behavior: ParserBehavior,
    parse_calls: Arc<AtomicUsize>,
}

impl TextInputImporter {
    fn new(descriptor: FormatDescriptor, behavior: ParserBehavior) -> (Self, Arc<AtomicUsize>) {
        let parse_calls = Arc::new(AtomicUsize::new(0));
        (
            Self {
                descriptor,
                behavior,
                parse_calls: Arc::clone(&parse_calls),
            },
            parse_calls,
        )
    }
}

impl Format for TextInputImporter {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        self.descriptor.clone()
    }

    fn detect(
        &self,
        _probe: &baozi_import::Probe<'_>,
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
        {
            self.parse_calls.fetch_add(1, Ordering::AcqRel);
            let diagnostic_source = context.diagnostic_source();
            match self.behavior {
                ParserBehavior::ExpectAccepted { options, expected } => {
                    let source_bytes = diagnostic_source.bytes();
                    context
                        .with_conformed_text_input(
                            diagnostic_source,
                            options,
                            |children, accepted, recoveries| {
                                assert_eq!(
                                    accepted
                                        .bom()
                                        .map(|bom| (bom.raw_range(), bom.requires_diagnostic())),
                                    expected.bom.map(|(start, end, diagnostic_required)| {
                                        (
                                            DiagnosticByteRange::new(start, end)
                                                .expect("expected BOM range must be valid"),
                                            diagnostic_required,
                                        )
                                    })
                                );
                                let lines = {
                                    let mut cursor = accepted.lines();
                                    let mut lines = Vec::new();
                                    while let Some(line) = cursor.next(children)? {
                                        lines.push(line);
                                    }
                                    lines
                                };
                                assert_eq!(lines.len(), expected.lines.len());
                                assert_eq!(
                                    lines
                                        .last()
                                        .map_or(0, |line| line.decoded_record_range().end),
                                    expected.text.len()
                                );
                                let mut replacement_index = 0;
                                for (index, (actual, expected_line)) in
                                    lines.iter().zip(expected.lines).enumerate()
                                {
                                    assert_eq!(actual.number(), u64::try_from(index + 1).unwrap());
                                    assert_eq!(actual.text(), expected_line.text);
                                    assert_eq!(
                                        actual.raw_content_range(),
                                        DiagnosticByteRange::new(
                                            expected_line.raw_start,
                                            expected_line.raw_end,
                                        )
                                        .expect("expected line raw range must be valid")
                                    );
                                    assert_eq!(
                                        actual.raw_record_range(),
                                        DiagnosticByteRange::new(
                                            expected_line.raw_start,
                                            expected_line.raw_record_end,
                                        )
                                        .expect("expected line record range must be valid")
                                    );
                                    assert_eq!(
                                        actual.decoded_content_range(),
                                        expected_line.decoded_start..expected_line.decoded_end
                                    );
                                    assert_eq!(
                                        actual.decoded_record_range(),
                                        expected_line.decoded_start
                                            ..expected_line.decoded_record_end
                                    );
                                    assert_eq!(actual.newline(), expected_line.newline);
                                    assert_eq!(
                                        actual.text(),
                                        &expected.text[actual.decoded_content_range()]
                                    );
                                    assert_eq!(
                                        &expected.text[actual.decoded_content_range().end
                                            ..actual.decoded_record_range().end],
                                        match actual.newline() {
                                            Some(TextNewline::Lf) => "\n",
                                            Some(TextNewline::CrLf) => "\r\n",
                                            Some(TextNewline::Cr) => "\r",
                                            Some(newline) => panic!(
                                                "fixture must use a recognized newline: {newline:?}"
                                            ),
                                            None => "",
                                        }
                                    );
                                    if expected.replacements.is_empty() {
                                        let raw_start = usize::try_from(expected_line.raw_start)
                                            .expect("fixture raw start must fit usize");
                                        let raw_end = usize::try_from(expected_line.raw_end)
                                            .expect("fixture raw end must fit usize");
                                        assert!(
                                            std::ptr::eq(
                                                actual.text().as_bytes(),
                                                &source_bytes[raw_start..raw_end],
                                            ),
                                            "valid UTF-8 lines must borrow the selected source bytes"
                                        );
                                    }
                                    assert_eq!(
                                        actual.replacements().len(),
                                        expected_line.replacement_count
                                    );
                                    for actual in actual.replacements() {
                                        let expected = expected.replacements.get(replacement_index).expect(
                                            "actual replacement must have an expected contract entry",
                                        );
                                        assert_eq!(
                                            actual.raw_range(),
                                            DiagnosticByteRange::new(
                                                expected.raw_start,
                                                expected.raw_end,
                                            )
                                            .expect("expected replacement raw range must be valid")
                                        );
                                        assert_eq!(actual.decoded_start(), expected.decoded_start);
                                        assert_eq!(actual.decoded_end(), expected.decoded_end);
                                        replacement_index += 1;
                                    }
                                }
                                assert_eq!(replacement_index, expected.replacements.len());
                                let borrowed_texts = lines
                                    .into_iter()
                                    .map(|line| line.text())
                                    .collect::<Vec<_>>();
                                let expected_texts = expected.lines.iter().map(|line| line.text);
                                assert!(borrowed_texts.into_iter().eq(expected_texts));
                                authorize_text_obligations(children, recoveries, accepted)
                            },
                        )?
                        .expect("test text input must conform");
                    Ok::<(), baozi_import::ParseFailure>(())
                }
                ParserBehavior::ExpectRejected {
                    options,
                    expected_kind,
                    expected_range,
                } => {
                    let rejected = context
                        .with_conformed_text_input(
                            diagnostic_source,
                            options,
                            |_children, _accepted, _recoveries| -> ParseResult<()> {
                                panic!("rejected text input must not invoke the callback")
                            },
                        )?
                        .expect_err("test text input must be rejected");
                    assert_eq!(rejected.kind(), expected_kind);
                    assert_eq!(
                        rejected.raw_range(),
                        expected_range.map(|(start, end)| {
                            DiagnosticByteRange::new(start, end)
                                .expect("expected violation range must be valid")
                        })
                    );
                    Err(context.format_failure(TestTextFailure))
                }
                ParserBehavior::PropagateScopeFailure { options } => {
                    context
                        .with_conformed_text_input(
                            diagnostic_source,
                            options,
                            |children, accepted, recoveries| {
                                authorize_text_obligations(children, recoveries, accepted)
                            },
                        )?
                        .expect("test text input should only fail through the exec");
                    Ok::<(), baozi_import::ParseFailure>(())
                }
                ParserBehavior::LeaveReplacementUnclassified { options } => {
                    context
                        .with_conformed_text_input(
                            diagnostic_source,
                            options,
                            |children, accepted, _recoveries| {
                                let mut lines = accepted.lines();
                                let mut found_replacement = false;
                                while let Some(line) = lines.next(children)? {
                                    found_replacement |= !line.replacements().is_empty();
                                }
                                assert!(
                                    found_replacement,
                                    "the fixture must expose at least one replacement"
                                );
                                Ok::<(), baozi_import::ParseFailure>(())
                            },
                        )?
                        .expect("test text input must conform before recovery classification");
                    Ok::<(), baozi_import::ParseFailure>(())
                }
                ParserBehavior::LeaveBomDiagnosticUnclassified { options } => {
                    context
                        .with_conformed_text_input(
                            diagnostic_source,
                            options,
                            |_children, accepted, _recoveries| {
                                assert!(
                                    accepted.bom().is_some_and(|bom| bom.requires_diagnostic()),
                                    "the fixture must expose a required BOM diagnostic"
                                );
                                Ok::<(), baozi_import::ParseFailure>(())
                            },
                        )?
                        .expect("test text input must conform before BOM classification");
                    Ok::<(), baozi_import::ParseFailure>(())
                }
                ParserBehavior::ClassifyReplacementOutOfOrder { options } => {
                    context
                        .with_conformed_text_input(
                            diagnostic_source,
                            options,
                            |children, accepted, recoveries| {
                                let line = accepted
                                    .lines()
                                    .next(children)?
                                    .expect("replacement fixture must have one line");
                                let replacement = line
                                    .replacements()
                                    .get(1)
                                    .expect("replacement fixture must have a second replacement");
                                recoveries.discard_replacement(children, replacement)
                            },
                        )?
                        .expect("test text input must conform before replacement classification");
                    Ok::<(), baozi_import::ParseFailure>(())
                }
                ParserBehavior::ExpectSourceRangeContractFailure { options } => {
                    let _ = context.with_conformed_text_input(
                        diagnostic_source,
                        options,
                        |_children, _accepted, _recoveries| -> ParseResult<()> {
                            panic!("an invalid source range must not invoke the callback")
                        },
                    )?;
                    panic!("the source range fixture must fail before conformance")
                }
                ParserBehavior::CallbackFailureWithPendingObligations { options } => {
                    let _ = context.with_conformed_text_input(
                        diagnostic_source,
                        options,
                        |children, _accepted, _recoveries| -> ParseResult<()> {
                            Err(children.format_failure(TestTextFailure))
                        },
                    )?;
                    panic!("the callback failure must remain terminal")
                }
                ParserBehavior::ExpectRecoveryProtocolFailure { options, violation } => {
                    context
                        .with_conformed_text_input(
                            diagnostic_source,
                            options,
                            |children, accepted, recoveries| {
                                let bom = accepted
                                    .bom()
                                    .filter(|bom| bom.requires_diagnostic())
                                    .expect("the protocol fixture must require a BOM diagnostic");
                                let line = {
                                    let mut lines = accepted.lines();
                                    loop {
                                        let line = lines.next(children)?.expect(
                                            "the protocol fixture must expose a replacement",
                                        );
                                        if !line.replacements().is_empty() {
                                            break line;
                                        }
                                    }
                                };
                                let replacement = line
                                    .replacements()
                                    .first()
                                    .expect("the protocol fixture must expose a replacement");
                                let bom_code = DiagnosticCode::new(ACCEPTED_BOM_CODE)
                                    .expect("static BOM diagnostic code must be valid");
                                let services = &mut *children;
                                match violation {
                                    RecoveryProtocolViolation::ReplacementBeforeBom => {
                                        recoveries.discard_replacement(services, replacement)
                                    }
                                    RecoveryProtocolViolation::BomTwice => {
                                        recoveries.record_bom_diagnostic(
                                            services,
                                            bom,
                                            bom_code,
                                            format_args!("accepted UTF-8 BOM in test text"),
                                        )?;
                                        recoveries.record_bom_diagnostic(
                                            services,
                                            bom,
                                            bom_code,
                                            format_args!("accepted UTF-8 BOM in test text"),
                                        )
                                    }
                                    RecoveryProtocolViolation::ReplacementTwice => {
                                        recoveries.record_bom_diagnostic(
                                            services,
                                            bom,
                                            bom_code,
                                            format_args!("accepted UTF-8 BOM in test text"),
                                        )?;
                                        recoveries.discard_replacement(services, replacement)?;
                                        recoveries.discard_replacement(services, replacement)
                                    }
                                }
                            },
                        )?
                        .expect("test text input must conform before recovery classification");
                    Ok::<(), baozi_import::ParseFailure>(())
                }
                ParserBehavior::ExpectAcceptedShape {
                    options,
                    line_count,
                    replacement_count,
                } => {
                    context
                        .with_conformed_text_input(
                            diagnostic_source,
                            options,
                            |children, accepted, recoveries| {
                                let mut actual_lines = 0usize;
                                let mut actual_replacements = 0usize;
                                let services = &mut *children;
                                let mut lines = accepted.lines();
                                while let Some(line) = lines.next(services)? {
                                    actual_lines += 1;
                                    actual_replacements += line.replacements().len();
                                    recoveries
                                        .discard_replacements(services, line.replacements())?;
                                }
                                assert_eq!(actual_lines, line_count);
                                assert_eq!(actual_replacements, replacement_count);
                                Ok::<(), baozi_import::ParseFailure>(())
                            },
                        )?
                        .expect("test text input shape must conform");
                    Ok::<(), baozi_import::ParseFailure>(())
                }
                ParserBehavior::ExpectRecordCursor {
                    options,
                    expected,
                    expected_raw_offset,
                    expect_exhausted,
                } => {
                    let mut cursor = context
                        .text_input_record_cursor(diagnostic_source, options)?
                        .expect("record cursor profile must be declared");
                    for (record_index, expected) in expected.iter().enumerate() {
                        cursor
                            .with_next_record(context, |children, accepted, recoveries| {
                                let mut lines = accepted.lines();
                                let line = lines
                                    .next(children)?
                                    .expect("each nonempty raw record must expose one line");
                                assert!(lines.next(children)?.is_none());
                                assert_eq!(
                                    line.number(),
                                    u64::try_from(record_index)
                                        .expect("fixture record index must fit u64")
                                        + 1
                                );
                                assert_eq!(line.text(), expected.text);
                                assert_eq!(
                                    line.raw_content_range(),
                                    DiagnosticByteRange::new(expected.raw_start, expected.raw_end)
                                        .expect("expected content range must be valid")
                                );
                                assert_eq!(
                                    line.raw_record_range(),
                                    DiagnosticByteRange::new(
                                        expected.raw_start,
                                        expected.raw_record_end,
                                    )
                                    .expect("expected record range must be valid")
                                );
                                assert_eq!(line.newline(), expected.newline);
                                authorize_text_obligations(children, recoveries, accepted)
                            })?
                            .expect("cursor record must conform")
                            .expect("cursor fixture must contain the expected record");
                    }
                    assert_eq!(cursor.raw_offset(), expected_raw_offset);
                    if expect_exhausted {
                        assert!(
                            cursor
                                .with_next_record(
                                    context,
                                    |_children, _accepted, _recoveries| -> ParseResult<()> {
                                        panic!("an exhausted cursor must not invoke the callback")
                                    },
                                )?
                                .expect("cursor exhaustion is not a conformance violation")
                                .is_none()
                        );
                    }
                    Ok::<(), baozi_import::ParseFailure>(())
                }
                ParserBehavior::ExerciseRecordCursorTransactions { options } => {
                    let mut cursor = context
                        .text_input_record_cursor(diagnostic_source, options)?
                        .expect("record cursor profile must be declared");
                    let caught = catch_unwind(AssertUnwindSafe(|| {
                        cursor.with_next_record(
                            context,
                            |_children, _accepted, _recoveries| -> ParseResult<()> {
                                panic!("record callback panic")
                            },
                        )
                    }));
                    assert!(caught.is_err());
                    assert_eq!(cursor.raw_offset(), 0);

                    cursor
                        .with_next_record(context, |children, accepted, recoveries| {
                            let line = accepted
                                .lines()
                                .next(children)?
                                .expect("retry must expose first record");
                            assert_eq!(line.text(), "a");
                            authorize_text_obligations(children, recoveries, accepted)
                        })?
                        .expect("the valid retry must conform")
                        .expect("the valid retry must invoke the callback");
                    assert_eq!(cursor.raw_offset(), 2);

                    for _ in 0..2 {
                        let violation = cursor
                            .with_next_record(
                                context,
                                |_children, _accepted, _recoveries| -> ParseResult<()> {
                                    panic!("an invalid record must not invoke the callback")
                                },
                            )?
                            .expect_err("the invalid record must remain a conformance violation");
                        assert_eq!(violation.kind(), TextConformanceViolationKind::InvalidUtf8);
                        assert_eq!(
                            violation.raw_range(),
                            Some(
                                DiagnosticByteRange::new(2, 3)
                                    .expect("expected retry range must be valid")
                            )
                        );
                        assert_eq!(cursor.raw_offset(), 2);
                    }
                    Ok::<(), baozi_import::ParseFailure>(())
                }
                ParserBehavior::ExpectRecordCursorRecoveries {
                    options,
                    record_count,
                } => {
                    let mut cursor = context
                        .text_input_record_cursor(diagnostic_source, options)?
                        .expect("record cursor profile must be declared");
                    for _ in 0..record_count {
                        cursor
                            .with_next_record(context, |children, accepted, recoveries| {
                                authorize_text_obligations(children, recoveries, accepted)
                            })?
                            .expect("recovery record must conform")
                            .expect("recovery fixture must contain every declared record");
                    }
                    Ok::<(), baozi_import::ParseFailure>(())
                }
                ParserBehavior::ExpectRecordCursorRejected {
                    options,
                    expected_kind,
                } => {
                    let violation =
                        match context.text_input_record_cursor(diagnostic_source, options)? {
                            Ok(_cursor) => panic!("record cursor declaration must be rejected"),
                            Err(violation) => violation,
                        };
                    assert_eq!(violation.kind(), expected_kind);
                    assert_eq!(violation.raw_range(), None);
                    Ok::<(), baozi_import::ParseFailure>(())
                }
                ParserBehavior::PropagateRecordCursorFailure { options } => {
                    let mut cursor = context
                        .text_input_record_cursor(diagnostic_source, options)?
                        .expect("record cursor profile must be declared");
                    let _unexpected =
                        cursor.with_next_record(context, |children, accepted, recoveries| {
                            authorize_text_obligations(children, recoveries, accepted)
                        })?;
                    panic!("the record cursor fixture must fail while processing its next record")
                }
            }
        }?;
        support::submit_minimal_scene(context)
    }
}

fn authorize_text_obligations<'session>(
    children: &mut ParseContext<'session, '_>,
    recoveries: &mut TextInputRecoveryTracker<'_, 'session>,
    accepted: &ConformedTextInput<'session, '_>,
) -> ParseResult<()> {
    let services = &mut *children;
    if let Some(bom) = accepted.bom().filter(|bom| bom.requires_diagnostic()) {
        let code = DiagnosticCode::new(ACCEPTED_BOM_CODE)
            .expect("static BOM diagnostic code must be valid");
        recoveries.record_bom_diagnostic(
            services,
            bom,
            code,
            format_args!("accepted UTF-8 BOM in test text"),
        )?;
    }
    let code = DiagnosticCode::new(INVALID_UTF8_REPLACEMENT_CODE)
        .expect("static replacement diagnostic code must be valid");
    let mut lines = accepted.lines();
    while let Some(line) = lines.next(services)? {
        for replacement in line.replacements() {
            recoveries.record_format_recovery(
                services,
                replacement,
                code,
                format_args!("replaced invalid UTF-8 in test text"),
            )?;
        }
    }
    Ok(())
}

struct TestTextFailure;

impl FormatFailureEvidenceProducer for TestTextFailure {
    fn code(&self) -> &str {
        FORMAT_FAILURE_CODE
    }
}

fn descriptor(profile: TextProfile) -> FormatDescriptor {
    FormatDescriptor::builder(
        FormatId::new(FORMAT_ID).expect("static format id must be valid"),
        "Text Input Conformance Contract",
    )
    .extensions(["txt"])
    .encoding(FormatEncoding::Text)
    .text_profile(profile)
    .capabilities([(FormatCapability::Geometry, CapabilityStatus::Supported)])
    .build()
    .expect("test descriptor must be valid")
}

fn binary_descriptor() -> FormatDescriptor {
    FormatDescriptor::builder(
        FormatId::new(FORMAT_ID).expect("static format id must be valid"),
        "Binary Descriptor Text Input Contract",
    )
    .extensions(["bin"])
    .encoding(FormatEncoding::Binary)
    .capabilities([(FormatCapability::Geometry, CapabilityStatus::Supported)])
    .build()
    .expect("test binary descriptor must be valid")
}

fn text_profile(
    bom_policy: TextBomPolicy,
    newlines: impl IntoIterator<Item = TextNewline>,
    decoding_modes: impl IntoIterator<Item = TextDecodingMode>,
    control_policy: TextControlPolicy,
) -> TextProfile {
    text_profile_with_lexical(
        bom_policy,
        newlines,
        decoding_modes,
        TextLexicalMode::Utf8Document,
        control_policy,
    )
}

fn text_profile_with_lexical(
    bom_policy: TextBomPolicy,
    newlines: impl IntoIterator<Item = TextNewline>,
    decoding_modes: impl IntoIterator<Item = TextDecodingMode>,
    lexical_mode: TextLexicalMode,
    control_policy: TextControlPolicy,
) -> TextProfile {
    TextProfile::builder(
        TextHardCaps::new(1024, 1024, 1024, 1024, 1024)
            .expect("positive text hard caps must be valid"),
    )
    .source_encodings([TextSourceEncoding::Utf8])
    .bom_policy(bom_policy)
    .newlines(newlines)
    .lexical_mode(lexical_mode)
    .decoding_modes(decoding_modes)
    .control_policy(control_policy)
    .build()
    .expect("test text profile must be valid")
}

fn request_for(importer: TextInputImporter, limits: ResourceLimits) -> ImportPlan {
    request_for_with_policies(
        importer,
        limits,
        ConformancePolicy::Strict,
        LossPolicy::preserve_or_fail(),
    )
}

fn request_for_with_policies(
    importer: TextInputImporter,
    limits: ResourceLimits,
    conformance_policy: ConformancePolicy,
    loss_policy: LossPolicy,
) -> ImportPlan {
    let mut registry = RegistryBuilder::new();
    registry
        .register(importer)
        .expect("test importer registration must succeed");
    let snapshot = registry
        .freeze(RegistryBuildLimits::default())
        .expect("test registry must freeze");
    let config = ImportConfigOverlay::default()
        .with_resource_limits(ResourceLimitsOverlay::from_limits(limits))
        .with_conformance_policy(conformance_policy)
        .with_loss_policy(loss_policy);
    snapshot
        .plan(
            &ImportRequest::from_layers(
                ImportRequestLayer::default(),
                ImportRequestLayer::new(config),
            ),
            OptionCompileLimits::default(),
        )
        .expect("test request must compile")
}

fn recovery_loss_policy() -> LossPolicy {
    LossPolicy::preserve_or_fail().allow(ImportLossKind::FormatRecovery)
}

#[allow(
    clippy::result_large_err,
    reason = "contract assertions inspect complete bounded import failure evidence"
)]
fn operation_result<T>(result: ImportResult<T>) -> Result<T, ImportFailure> {
    match result {
        Ok(value) => Ok(value),
        Err(error) => match error.into_operation_failure() {
            Ok(failure) => Err(failure),
            Err(source) => panic!("test failed before session creation: {source}"),
        },
    }
}

#[allow(
    clippy::result_large_err,
    reason = "contract assertions inspect complete bounded import failure evidence"
)]
fn read_bytes(request: &ImportPlan, bytes: &[u8]) -> Result<ImportReport, ImportFailure> {
    operation_result(request.read_bytes(
        baozi_io::AssetPath::new(SOURCE).expect("static source path must be valid"),
        bytes,
        ImportOperationControl::default(),
    ))
}

#[allow(
    clippy::result_large_err,
    reason = "contract assertions inspect complete bounded import failure evidence"
)]
fn import_text_shape(
    bytes: &[u8],
    decoding_mode: TextDecodingMode,
    line_count: usize,
    replacement_count: usize,
    limits: ResourceLimits,
) -> Result<ImportReport, ImportFailure> {
    let profile = text_profile(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf],
        [
            TextDecodingMode::RejectInvalid,
            TextDecodingMode::ReplaceInvalidUtf8,
        ],
        TextControlPolicy::RejectAll,
    );
    let (importer, _) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::ExpectAcceptedShape {
            options: TextInputOptions::new(decoding_mode, "test-text"),
            line_count,
            replacement_count,
        },
    );
    let request = request_for(importer, limits);
    read_bytes(&request, bytes)
}

fn line_index_peak(report: &ImportReport) -> u64 {
    report
        .ledger()
        .dimension(ImportDimension::LineIndexBytes)
        .map_or(0, |evidence| evidence.peak_live_bytes())
}

fn assert_replacement_recovery(
    report: &ImportReport,
    expected_ranges: impl IntoIterator<Item = (u64, u64)>,
) {
    let expected_ranges: Vec<(u64, u64)> = expected_ranges.into_iter().collect();
    assert_eq!(report.loss_evidence().len(), expected_ranges.len());
    assert_eq!(report.diagnostics().len(), expected_ranges.len());
    for (index, (start, end)) in expected_ranges.into_iter().enumerate() {
        let range = DiagnosticByteRange::new(start, end).expect("expected range must be valid");
        let evidence = &report.loss_evidence()[index];
        assert_eq!(evidence.kind(), ImportLossKind::FormatRecovery);
        assert_eq!(evidence.disposition(), ImportLossDisposition::Applied);
        assert_eq!(evidence.code().as_str(), INVALID_UTF8_REPLACEMENT_CODE);
        assert_eq!(evidence.raw_range(), Some(range));

        let diagnostic = &report.diagnostics()[index];
        assert_eq!(diagnostic.severity(), DiagnosticSeverity::Warning);
        assert_eq!(diagnostic.code().as_str(), INVALID_UTF8_REPLACEMENT_CODE);
        assert_eq!(diagnostic.source().as_str(), SOURCE);
        assert_eq!(diagnostic.byte_range(), Some(range));
    }
}

fn assert_replacement_recovery_locations(
    report: &ImportReport,
    expected: impl IntoIterator<Item = ((u64, u64), (u64, u64))>,
) {
    let expected = expected.into_iter().collect::<Vec<_>>();
    assert_eq!(report.diagnostics().len(), expected.len());
    for (diagnostic, ((start, end), (line, column))) in report.diagnostics().iter().zip(expected) {
        assert_eq!(
            diagnostic.byte_range(),
            Some(DiagnosticByteRange::new(start, end).expect("expected range must be valid"))
        );
        let location = diagnostic
            .line_column()
            .expect("text recovery must publish a source location");
        assert_eq!((location.line(), location.column()), (line, column));
    }
}

fn assert_text_storage_released(failure: &ImportFailure) {
    for dimension in [
        ImportDimension::DecodedTextBytes,
        ImportDimension::LineIndexBytes,
    ] {
        if let Some(evidence) = failure.ledger().dimension(dimension) {
            assert_eq!(evidence.current_live_bytes(), 0);
        }
    }
    assert_eq!(failure.ledger().current_live_bytes(), 0);
}

fn assert_bounded_decode_work(failure: &ImportFailure, maximum: u64) {
    let decode_work = failure
        .ledger()
        .dimension(ImportDimension::DecodeWork)
        .expect("decode work must be accounted");
    assert!(decode_work.attempted() > 0);
    assert!(decode_work.attempted() >= decode_work.consumed());
    assert!(decode_work.attempted() <= maximum);
}

fn assert_no_decode_work(failure: &ImportFailure) {
    if let Some(decode_work) = failure.ledger().dimension(ImportDimension::DecodeWork) {
        assert_eq!(decode_work.attempted(), 0);
        assert_eq!(decode_work.consumed(), 0);
    }
}

fn assert_format_violation(failure: &ImportFailure) {
    let ImportCause::Format(format) = failure.cause() else {
        panic!("text conformance violation must remain a format-owned failure")
    };
    assert!(matches!(
        failure.cause().owner(),
        CauseOwner::Format(format) if format.as_str() == FORMAT_ID
    ));
    assert_eq!(format.code(), FORMAT_FAILURE_CODE);
    assert_text_storage_released(failure);
}

fn assert_replacement_recovery_rejected(
    failure: &ImportFailure,
    expected_disposition: ImportLossDisposition,
    expected_range: (u64, u64),
) {
    let ImportCause::Scope(abort) = failure.cause() else {
        panic!("replacement recovery policy rejection must remain import-owned")
    };
    assert_eq!(failure.cause().owner(), CauseOwner::Import);
    match expected_disposition {
        ImportLossDisposition::RejectedByConformance => assert!(matches!(
            abort.cause(),
            ScopeAbortCause::FormatRecoveryRejectedByConformance { code }
                if code.as_str() == INVALID_UTF8_REPLACEMENT_CODE
        )),
        ImportLossDisposition::RejectedByLossPolicy => assert!(matches!(
            abort.cause(),
            ScopeAbortCause::FormatRecoveryRejectedByLossPolicy { code }
                if code.as_str() == INVALID_UTF8_REPLACEMENT_CODE
        )),
        ImportLossDisposition::Applied => panic!("applied recovery must not be rejected"),
    }

    let range = DiagnosticByteRange::new(expected_range.0, expected_range.1)
        .expect("expected recovery range must be valid");
    assert_eq!(failure.loss_evidence().len(), 1);
    assert_eq!(
        failure.loss_evidence()[0].kind(),
        ImportLossKind::FormatRecovery
    );
    assert_eq!(
        failure.loss_evidence()[0].disposition(),
        expected_disposition
    );
    assert_eq!(
        failure.loss_evidence()[0].code().as_str(),
        INVALID_UTF8_REPLACEMENT_CODE
    );
    assert_eq!(failure.loss_evidence()[0].raw_range(), Some(range));
    assert_eq!(failure.diagnostics().len(), 1);
    assert_eq!(
        failure.diagnostics()[0].code().as_str(),
        INVALID_UTF8_REPLACEMENT_CODE
    );
    assert_eq!(failure.diagnostics()[0].byte_range(), Some(range));
    assert_eq!(failure.ledger().current_live_bytes(), 0);
}

fn assert_scope_resource_limit(failure: &ImportFailure, expected_limit: u64) {
    assert_eq!(failure.cause().owner(), CauseOwner::Import);
    assert!(matches!(
        failure.cause(),
        ImportCause::Scope(abort)
            if matches!(
                abort.cause(),
                ScopeAbortCause::ResourceLimit { limit, .. } if *limit == expected_limit
            )
    ));
    assert_eq!(failure.ledger().current_live_bytes(), 0);
}

fn assert_scope_descriptor_contract(failure: &ImportFailure, expected_code: &'static str) {
    assert_eq!(failure.cause().owner(), CauseOwner::Import);
    assert!(matches!(
        failure.cause(),
        ImportCause::Scope(abort)
            if matches!(
                abort.cause(),
                ScopeAbortCause::DescriptorContract { code } if *code == expected_code
            )
    ));
    assert_eq!(failure.ledger().current_live_bytes(), 0);
}

#[test]
fn valid_utf8_lines_borrow_the_source_in_both_decoding_modes() {
    for decoding_mode in [
        TextDecodingMode::RejectInvalid,
        TextDecodingMode::ReplaceInvalidUtf8,
    ] {
        let profile = text_profile(
            TextBomPolicy::Forbidden,
            [TextNewline::Lf, TextNewline::CrLf],
            [
                TextDecodingMode::RejectInvalid,
                TextDecodingMode::ReplaceInvalidUtf8,
            ],
            TextControlPolicy::AllowHorizontalTab,
        );
        let (importer, parse_calls) = TextInputImporter::new(
            descriptor(profile),
            ParserBehavior::ExpectAccepted {
                options: TextInputOptions::new(decoding_mode, "test-text"),
                expected: ExpectedAccepted {
                    text: "v 1\r\n\tcaf\u{e9}\n",
                    bom: None,
                    lines: &[
                        ExpectedLine {
                            text: "v 1",
                            raw_start: 0,
                            raw_end: 3,
                            raw_record_end: 5,
                            decoded_start: 0,
                            decoded_end: 3,
                            decoded_record_end: 5,
                            newline: Some(TextNewline::CrLf),
                            replacement_count: 0,
                        },
                        ExpectedLine {
                            text: "\tcaf\u{e9}",
                            raw_start: 5,
                            raw_end: 11,
                            raw_record_end: 12,
                            decoded_start: 5,
                            decoded_end: 11,
                            decoded_record_end: 12,
                            newline: Some(TextNewline::Lf),
                            replacement_count: 0,
                        },
                    ],
                    replacements: &[],
                },
            },
        );
        let mut limits = ResourceLimits::default();
        limits.max_line_index_bytes = 0;
        let request = request_for(importer, limits);

        let report = read_bytes(&request, b"v 1\r\n\tcaf\xc3\xa9\n")
            .expect("valid profiled UTF-8 text must borrow the source without a line directory");

        assert_eq!(parse_calls.load(Ordering::Acquire), 1);
        for dimension in [
            ImportDimension::DecodedTextBytes,
            ImportDimension::LineIndexBytes,
        ] {
            if let Some(evidence) = report.ledger().dimension(dimension) {
                assert_eq!(evidence.peak_live_bytes(), 0);
            }
        }
        assert_eq!(report.ledger().current_live_bytes(), 0);
    }
}

#[test]
fn borrowed_lines_keep_utf8_and_source_ranges_across_validation_windows() {
    let mut cases = Vec::new();
    for character in ['é', '€', '🐉'] {
        let prefix = 2_048 - "head\n".len() - (character.len_utf8() - 1);
        cases.push(format!(
            "{}{character}{}",
            "x".repeat(prefix),
            "y".repeat(4_097)
        ));
    }
    // The CR is the last byte of a window; discovering its LF advances the window first.
    cases.push("x".repeat(2_042));
    for long_line in cases {
        let long_line: &'static str = Box::leak(long_line.into_boxed_str());
        let text: &'static str =
            Box::leak(format!("head\n{long_line}\r\nshort\n").into_boxed_str());
        let long_end = 5 + long_line.len();
        let short_start = long_end + 2;
        let lines: &'static [ExpectedLine] = Box::leak(
            vec![
                ExpectedLine {
                    text: "head",
                    raw_start: 0,
                    raw_end: 4,
                    raw_record_end: 5,
                    decoded_start: 0,
                    decoded_end: 4,
                    decoded_record_end: 5,
                    newline: Some(TextNewline::Lf),
                    replacement_count: 0,
                },
                ExpectedLine {
                    text: long_line,
                    raw_start: 5,
                    raw_end: long_end as u64,
                    raw_record_end: short_start as u64,
                    decoded_start: 5,
                    decoded_end: long_end,
                    decoded_record_end: short_start,
                    newline: Some(TextNewline::CrLf),
                    replacement_count: 0,
                },
                ExpectedLine {
                    text: "short",
                    raw_start: short_start as u64,
                    raw_end: (short_start + 5) as u64,
                    raw_record_end: text.len() as u64,
                    decoded_start: short_start,
                    decoded_end: short_start + 5,
                    decoded_record_end: text.len(),
                    newline: Some(TextNewline::Lf),
                    replacement_count: 0,
                },
            ]
            .into_boxed_slice(),
        );
        let profile =
            TextProfile::builder(TextHardCaps::new(16_384, 16_384, 1_024, 1_024, 1_024).unwrap())
                .source_encodings([TextSourceEncoding::Utf8])
                .bom_policy(TextBomPolicy::Forbidden)
                .newlines([TextNewline::Lf, TextNewline::CrLf])
                .lexical_mode(TextLexicalMode::Utf8Document)
                .decoding_modes([TextDecodingMode::RejectInvalid])
                .control_policy(TextControlPolicy::RejectAll)
                .build()
                .unwrap();
        let (importer, _) = TextInputImporter::new(
            descriptor(profile),
            ParserBehavior::ExpectAccepted {
                options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "window-text"),
                expected: ExpectedAccepted {
                    text,
                    bom: None,
                    lines,
                    replacements: &[],
                },
            },
        );
        let mut limits = ResourceLimits::default();
        limits.max_line_index_bytes = 0;
        let report = read_bytes(&request_for(importer, limits), text.as_bytes())
            .expect("multibyte windows and a crossing line must keep exact borrowed views");
        assert_eq!(report.ledger().current_live_bytes(), 0);
        assert_eq!(line_index_peak(&report), 0);
    }
}

#[test]
fn accepted_bom_is_classified_and_removed_without_shifting_raw_lines() {
    let profile = text_profile(
        TextBomPolicy::Accepted,
        [TextNewline::Lf],
        [TextDecodingMode::RejectInvalid],
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::ExpectAccepted {
            options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text"),
            expected: ExpectedAccepted {
                text: "o\n",
                bom: Some((0, 3, false)),
                lines: &[ExpectedLine {
                    text: "o",
                    raw_start: 3,
                    raw_end: 4,
                    raw_record_end: 5,
                    decoded_start: 0,
                    decoded_end: 1,
                    decoded_record_end: 2,
                    newline: Some(TextNewline::Lf),
                    replacement_count: 0,
                }],
                replacements: &[],
            },
        },
    );
    let request = request_for(importer, ResourceLimits::default());

    let report =
        read_bytes(&request, b"\xef\xbb\xbfo\n").expect("accepted BOM must not reach grammar");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    assert_eq!(report.ledger().current_live_bytes(), 0);
}

#[test]
fn empty_and_bom_only_inputs_have_no_grammar_lines() {
    for (bytes, expected_bom) in [
        (&b""[..], None),
        (&b"\xef\xbb\xbf"[..], Some((0, 3, false))),
    ] {
        let profile = text_profile(
            TextBomPolicy::Accepted,
            [TextNewline::Lf],
            [TextDecodingMode::RejectInvalid],
            TextControlPolicy::RejectAll,
        );
        let (importer, parse_calls) = TextInputImporter::new(
            descriptor(profile),
            ParserBehavior::ExpectAccepted {
                options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text"),
                expected: ExpectedAccepted {
                    text: "",
                    bom: expected_bom,
                    lines: &[],
                    replacements: &[],
                },
            },
        );
        let request = request_for(importer, ResourceLimits::default());

        let report = read_bytes(&request, bytes)
            .expect("empty decoded input must not manufacture a grammar record");

        assert_eq!(parse_calls.load(Ordering::Acquire), 1);
        assert_eq!(report.ledger().current_live_bytes(), 0);
    }
}

#[test]
fn raw_base_offsets_apply_to_cr_lines_without_reinterpreting_mid_source_bom() {
    let profile = text_profile(
        TextBomPolicy::AcceptedWithDiagnostic,
        [TextNewline::Cr],
        [TextDecodingMode::RejectInvalid],
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::ExpectAccepted {
            options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text")
                .with_raw_base(100),
            expected: ExpectedAccepted {
                text: "\u{feff}a\rz",
                bom: None,
                lines: &[
                    ExpectedLine {
                        text: "\u{feff}a",
                        raw_start: 100,
                        raw_end: 104,
                        raw_record_end: 105,
                        decoded_start: 0,
                        decoded_end: 4,
                        decoded_record_end: 5,
                        newline: Some(TextNewline::Cr),
                        replacement_count: 0,
                    },
                    ExpectedLine {
                        text: "z",
                        raw_start: 105,
                        raw_end: 106,
                        raw_record_end: 106,
                        decoded_start: 5,
                        decoded_end: 6,
                        decoded_record_end: 6,
                        newline: None,
                        replacement_count: 0,
                    },
                ],
                replacements: &[],
            },
        },
    );
    let request = request_for(importer, ResourceLimits::default());
    let mut bytes = vec![b'x'; 100];
    bytes.extend_from_slice(b"\xef\xbb\xbfa\rz");

    let report = read_bytes(&request, &bytes)
        .expect("raw-base text conformance must preserve shifted offsets");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    assert!(report.diagnostics().is_empty());
    assert_eq!(report.ledger().current_live_bytes(), 0);
}

#[test]
fn line_view_preserves_empty_records_and_cross_line_replacement_mapping() {
    let profile = text_profile(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf, TextNewline::CrLf],
        [
            TextDecodingMode::RejectInvalid,
            TextDecodingMode::ReplaceInvalidUtf8,
        ],
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::ExpectAccepted {
            options: TextInputOptions::new(TextDecodingMode::ReplaceInvalidUtf8, "test-text"),
            expected: ExpectedAccepted {
                text: "\n\r\na\u{fffd}\r\nz\u{fffd}",
                bom: None,
                lines: &[
                    ExpectedLine {
                        text: "",
                        raw_start: 0,
                        raw_end: 0,
                        raw_record_end: 1,
                        decoded_start: 0,
                        decoded_end: 0,
                        decoded_record_end: 1,
                        newline: Some(TextNewline::Lf),
                        replacement_count: 0,
                    },
                    ExpectedLine {
                        text: "",
                        raw_start: 1,
                        raw_end: 1,
                        raw_record_end: 3,
                        decoded_start: 1,
                        decoded_end: 1,
                        decoded_record_end: 3,
                        newline: Some(TextNewline::CrLf),
                        replacement_count: 0,
                    },
                    ExpectedLine {
                        text: "a\u{fffd}",
                        raw_start: 3,
                        raw_end: 5,
                        raw_record_end: 7,
                        decoded_start: 3,
                        decoded_end: 7,
                        decoded_record_end: 9,
                        newline: Some(TextNewline::CrLf),
                        replacement_count: 1,
                    },
                    ExpectedLine {
                        text: "z\u{fffd}",
                        raw_start: 7,
                        raw_end: 10,
                        raw_record_end: 10,
                        decoded_start: 9,
                        decoded_end: 13,
                        decoded_record_end: 13,
                        newline: None,
                        replacement_count: 1,
                    },
                ],
                replacements: &[
                    ExpectedReplacement {
                        raw_start: 4,
                        raw_end: 5,
                        decoded_start: 4,
                        decoded_end: 7,
                    },
                    ExpectedReplacement {
                        raw_start: 8,
                        raw_end: 10,
                        decoded_start: 10,
                        decoded_end: 13,
                    },
                ],
            },
        },
    );
    let request = request_for_with_policies(
        importer,
        ResourceLimits::default(),
        ConformancePolicy::AllowDeclaredRecovery,
        recovery_loss_policy(),
    );

    let report = read_bytes(&request, b"\n\r\na\xff\r\nz\xe2\x82")
        .expect("line mapping must remain stable after UTF-8 replacement expansion");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    assert_replacement_recovery(&report, [(4, 5), (8, 10)]);
    assert_eq!(report.ledger().current_live_bytes(), 0);
}

#[test]
fn recovery_locations_follow_the_declared_cr_newline_profile() {
    let profile = text_profile(
        TextBomPolicy::Forbidden,
        [TextNewline::Cr],
        [
            TextDecodingMode::RejectInvalid,
            TextDecodingMode::ReplaceInvalidUtf8,
        ],
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::ExpectAccepted {
            options: TextInputOptions::new(TextDecodingMode::ReplaceInvalidUtf8, "test-text"),
            expected: ExpectedAccepted {
                text: "a\r\u{fffd}",
                bom: None,
                lines: &[
                    ExpectedLine {
                        text: "a",
                        raw_start: 0,
                        raw_end: 1,
                        raw_record_end: 2,
                        decoded_start: 0,
                        decoded_end: 1,
                        decoded_record_end: 2,
                        newline: Some(TextNewline::Cr),
                        replacement_count: 0,
                    },
                    ExpectedLine {
                        text: "\u{fffd}",
                        raw_start: 2,
                        raw_end: 3,
                        raw_record_end: 3,
                        decoded_start: 2,
                        decoded_end: 5,
                        decoded_record_end: 5,
                        newline: None,
                        replacement_count: 1,
                    },
                ],
                replacements: &[ExpectedReplacement {
                    raw_start: 2,
                    raw_end: 3,
                    decoded_start: 2,
                    decoded_end: 5,
                }],
            },
        },
    );
    let request = request_for_with_policies(
        importer,
        ResourceLimits::default(),
        ConformancePolicy::AllowDeclaredRecovery,
        recovery_loss_policy(),
    );

    let report = read_bytes(&request, b"a\r\xff")
        .expect("declared CR text recovery must preserve raw locations");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    assert_replacement_recovery_locations(&report, [((2, 3), (2, 1))]);
    assert_eq!(report.ledger().current_live_bytes(), 0);
}

#[test]
fn replace_invalid_utf8_records_raw_and_decoded_spans() {
    let profile = text_profile(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf],
        [
            TextDecodingMode::RejectInvalid,
            TextDecodingMode::ReplaceInvalidUtf8,
        ],
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::ExpectAccepted {
            options: TextInputOptions::new(TextDecodingMode::ReplaceInvalidUtf8, "test-text"),
            expected: ExpectedAccepted {
                text: "a\u{fffd}b\u{fffd}",
                bom: None,
                lines: &[ExpectedLine {
                    text: "a\u{fffd}b\u{fffd}",
                    raw_start: 0,
                    raw_end: 5,
                    raw_record_end: 5,
                    decoded_start: 0,
                    decoded_end: 8,
                    decoded_record_end: 8,
                    newline: None,
                    replacement_count: 2,
                }],
                replacements: &[
                    ExpectedReplacement {
                        raw_start: 1,
                        raw_end: 2,
                        decoded_start: 1,
                        decoded_end: 4,
                    },
                    ExpectedReplacement {
                        raw_start: 3,
                        raw_end: 5,
                        decoded_start: 5,
                        decoded_end: 8,
                    },
                ],
            },
        },
    );
    let request = request_for_with_policies(
        importer,
        ResourceLimits::default(),
        ConformancePolicy::AllowDeclaredRecovery,
        recovery_loss_policy(),
    );

    let report =
        read_bytes(&request, b"a\xffb\xe2\x82").expect("declared recovery mode must conform");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    assert_replacement_recovery(&report, [(1, 2), (3, 5)]);
    for dimension in [
        ImportDimension::DecodedTextBytes,
        ImportDimension::LineIndexBytes,
    ] {
        let evidence = report
            .ledger()
            .dimension(dimension)
            .expect("actual replacement must acquire decoded text and replacement metadata");
        assert!(evidence.peak_live_bytes() > 0);
        assert_eq!(evidence.current_live_bytes(), 0);
    }
    assert_eq!(report.ledger().current_live_bytes(), 0);
}

#[test]
fn replacement_ranges_remain_source_relative_after_a_nonzero_raw_base() {
    let profile = text_profile(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf],
        [
            TextDecodingMode::RejectInvalid,
            TextDecodingMode::ReplaceInvalidUtf8,
        ],
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::ExpectAccepted {
            options: TextInputOptions::new(TextDecodingMode::ReplaceInvalidUtf8, "test-text")
                .with_raw_base(2),
            expected: ExpectedAccepted {
                text: "a\u{fffd}b",
                bom: None,
                lines: &[ExpectedLine {
                    text: "a\u{fffd}b",
                    raw_start: 2,
                    raw_end: 5,
                    raw_record_end: 5,
                    decoded_start: 0,
                    decoded_end: 5,
                    decoded_record_end: 5,
                    newline: None,
                    replacement_count: 1,
                }],
                replacements: &[ExpectedReplacement {
                    raw_start: 3,
                    raw_end: 4,
                    decoded_start: 1,
                    decoded_end: 4,
                }],
            },
        },
    );
    let request = request_for_with_policies(
        importer,
        ResourceLimits::default(),
        ConformancePolicy::AllowDeclaredRecovery,
        recovery_loss_policy(),
    );

    let report = read_bytes(&request, b"xxa\xffb")
        .expect("replacement evidence must retain absolute source offsets");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    assert_replacement_recovery(&report, [(3, 4)]);
    assert_eq!(report.ledger().current_live_bytes(), 0);
}

#[test]
fn replacement_recovery_requires_common_policies_before_parse_success() {
    for (conformance_policy, loss_policy, expected_disposition) in [
        (
            ConformancePolicy::Strict,
            recovery_loss_policy(),
            ImportLossDisposition::RejectedByConformance,
        ),
        (
            ConformancePolicy::AllowDeclaredRecovery,
            LossPolicy::preserve_or_fail(),
            ImportLossDisposition::RejectedByLossPolicy,
        ),
    ] {
        let profile = text_profile(
            TextBomPolicy::Forbidden,
            [TextNewline::Lf],
            [
                TextDecodingMode::RejectInvalid,
                TextDecodingMode::ReplaceInvalidUtf8,
            ],
            TextControlPolicy::RejectAll,
        );
        let (importer, parse_calls) = TextInputImporter::new(
            descriptor(profile),
            ParserBehavior::PropagateScopeFailure {
                options: TextInputOptions::new(TextDecodingMode::ReplaceInvalidUtf8, "test-text"),
            },
        );
        let request = request_for_with_policies(
            importer,
            ResourceLimits::default(),
            conformance_policy,
            loss_policy,
        );

        let failure = read_bytes(&request, b"a\xff")
            .expect_err("common policy gates must reject replacement recovery");

        assert_eq!(parse_calls.load(Ordering::Acquire), 1);
        assert_replacement_recovery_rejected(&failure, expected_disposition, (1, 2));
    }
}

#[test]
fn unclassified_replacement_cannot_publish_parse_success() {
    for (conformance_policy, loss_policy) in [
        (ConformancePolicy::Strict, recovery_loss_policy()),
        (
            ConformancePolicy::AllowDeclaredRecovery,
            LossPolicy::preserve_or_fail(),
        ),
    ] {
        let profile = text_profile(
            TextBomPolicy::Forbidden,
            [TextNewline::Lf],
            [
                TextDecodingMode::RejectInvalid,
                TextDecodingMode::ReplaceInvalidUtf8,
            ],
            TextControlPolicy::RejectAll,
        );
        let (importer, parse_calls) = TextInputImporter::new(
            descriptor(profile),
            ParserBehavior::LeaveReplacementUnclassified {
                options: TextInputOptions::new(TextDecodingMode::ReplaceInvalidUtf8, "test-text"),
            },
        );
        let request = request_for_with_policies(
            importer,
            ResourceLimits::default(),
            conformance_policy,
            loss_policy,
        );

        let failure = read_bytes(&request, b"a\xff")
            .expect_err("unclassified replacement must prevent parse success");

        assert_eq!(parse_calls.load(Ordering::Acquire), 1);
        assert_scope_descriptor_contract(&failure, "text-input-replacement-unclassified");
    }
}

#[test]
fn completion_protocol_requires_bom_diagnostics_and_ordered_replacements() {
    let bom_profile = text_profile(
        TextBomPolicy::AcceptedWithDiagnostic,
        [TextNewline::Lf],
        [TextDecodingMode::RejectInvalid],
        TextControlPolicy::RejectAll,
    );
    let (bom_importer, bom_parse_calls) = TextInputImporter::new(
        descriptor(bom_profile),
        ParserBehavior::LeaveBomDiagnosticUnclassified {
            options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text"),
        },
    );
    let bom_request = request_for(bom_importer, ResourceLimits::default());
    let bom_failure = read_bytes(&bom_request, b"\xef\xbb\xbfa")
        .expect_err("required BOM diagnostic must prevent parse success when omitted");
    assert_eq!(bom_parse_calls.load(Ordering::Acquire), 1);
    assert_scope_descriptor_contract(&bom_failure, "text-input-bom-diagnostic-unclassified");

    let replacement_profile = text_profile(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf],
        [
            TextDecodingMode::RejectInvalid,
            TextDecodingMode::ReplaceInvalidUtf8,
        ],
        TextControlPolicy::RejectAll,
    );
    let (replacement_importer, replacement_parse_calls) = TextInputImporter::new(
        descriptor(replacement_profile),
        ParserBehavior::ClassifyReplacementOutOfOrder {
            options: TextInputOptions::new(TextDecodingMode::ReplaceInvalidUtf8, "test-text"),
        },
    );
    let replacement_request = request_for(replacement_importer, ResourceLimits::default());
    let replacement_failure = read_bytes(&replacement_request, b"\xff\xfe")
        .expect_err("replacement classification must follow source order");
    assert_eq!(replacement_parse_calls.load(Ordering::Acquire), 1);
    assert_scope_descriptor_contract(&replacement_failure, "text-input-replacement-out-of-order");
}

#[test]
fn text_input_source_range_rejects_invalid_offsets_before_conformance() {
    let profile = text_profile(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf],
        [TextDecodingMode::RejectInvalid],
        TextControlPolicy::RejectAll,
    );
    for (options, expected_code) in [
        (
            TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text").with_raw_base(2),
            "text-input-source-offset-out-of-bounds",
        ),
        (
            TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text")
                .with_raw_base(u64::MAX),
            "text-input-source-offset-out-of-bounds",
        ),
        (
            TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text").with_raw_end(2),
            "text-input-source-offset-out-of-bounds",
        ),
        (
            TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text")
                .with_raw_base(1)
                .with_raw_end(0),
            "text-input-source-offset-out-of-bounds",
        ),
    ] {
        let (importer, parse_calls) = TextInputImporter::new(
            descriptor(profile.clone()),
            ParserBehavior::ExpectSourceRangeContractFailure { options },
        );
        let request = request_for(importer, ResourceLimits::default());
        let failure = read_bytes(&request, b"\xff")
            .expect_err("an invalid source range must fail before conformance");

        assert_eq!(parse_calls.load(Ordering::Acquire), 1);
        assert_scope_descriptor_contract(&failure, expected_code);
        assert_no_decode_work(&failure);
        assert_text_storage_released(&failure);
    }
}

#[test]
fn bounded_source_range_conforms_only_the_selected_bytes() {
    let profile = text_profile(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf, TextNewline::CrLf],
        [TextDecodingMode::RejectInvalid],
        TextControlPolicy::RejectAll,
    );
    let (accepted_importer, accepted_calls) = TextInputImporter::new(
        descriptor(profile.clone()),
        ParserBehavior::ExpectAccepted {
            options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text")
                .with_raw_base(1)
                .with_raw_end(4),
            expected: ExpectedAccepted {
                text: "A\r\n",
                bom: None,
                lines: &[ExpectedLine {
                    text: "A",
                    raw_start: 1,
                    raw_end: 2,
                    raw_record_end: 4,
                    decoded_start: 0,
                    decoded_end: 1,
                    decoded_record_end: 3,
                    newline: Some(TextNewline::CrLf),
                    replacement_count: 0,
                }],
                replacements: &[],
            },
        },
    );
    let accepted_request = request_for(accepted_importer, ResourceLimits::default());
    read_bytes(&accepted_request, b"xA\r\n\xff")
        .expect("bytes outside the bounded range must remain untouched");
    assert_eq!(accepted_calls.load(Ordering::Acquire), 1);

    let (rejected_importer, rejected_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::ExpectRejected {
            options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text")
                .with_raw_base(1)
                .with_raw_end(5),
            expected_kind: TextConformanceViolationKind::InvalidUtf8,
            expected_range: Some((4, 5)),
        },
    );
    let rejected_request = request_for(rejected_importer, ResourceLimits::default());
    read_bytes(&rejected_request, b"xA\r\n\xff")
        .expect_err("extending the range must expose the invalid byte");
    assert_eq!(rejected_calls.load(Ordering::Acquire), 1);
}

#[test]
fn record_cursor_preserves_exact_ranges_and_can_stop_before_invalid_suffix() {
    let profile = text_profile(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf, TextNewline::CrLf],
        [TextDecodingMode::RejectInvalid],
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::ExpectRecordCursor {
            options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text"),
            expected: &[
                ExpectedRecord {
                    text: "a",
                    raw_start: 0,
                    raw_end: 1,
                    raw_record_end: 3,
                    newline: Some(TextNewline::CrLf),
                },
                ExpectedRecord {
                    text: "",
                    raw_start: 3,
                    raw_end: 3,
                    raw_record_end: 4,
                    newline: Some(TextNewline::Lf),
                },
            ],
            expected_raw_offset: 4,
            expect_exhausted: false,
        },
    );
    let request = request_for(importer, ResourceLimits::default());

    read_bytes(&request, b"a\r\n\nb\xff")
        .expect("stopping the cursor must not inspect the invalid suffix");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
}

#[test]
fn record_cursor_boundary_scan_is_decode_work_and_ignores_binary_suffix_size() {
    const EXPECTED: &[ExpectedRecord] = &[ExpectedRecord {
        text: "a",
        raw_start: 0,
        raw_end: 1,
        raw_record_end: 2,
        newline: Some(TextNewline::Lf),
    }];
    let mut long_suffix = vec![0xff; 64 * 1024];
    long_suffix.splice(0..0, b"a\n".iter().copied());
    let mut longer_suffix = vec![0xff; 128 * 1024];
    longer_suffix.splice(0..0, b"a\n".iter().copied());
    let fixtures = [
        &b"a\n\xff"[..],
        long_suffix.as_slice(),
        longer_suffix.as_slice(),
    ];
    let mut bounded_work = None;

    for bytes in fixtures {
        let profile =
            TextProfile::builder(TextHardCaps::new(256 * 1024, 1024, 1024, 1024, 1024).unwrap())
                .source_encodings([TextSourceEncoding::Utf8])
                .bom_policy(TextBomPolicy::Forbidden)
                .newlines([TextNewline::Lf])
                .lexical_mode(TextLexicalMode::Utf8Document)
                .decoding_modes([TextDecodingMode::RejectInvalid])
                .control_policy(TextControlPolicy::RejectAll)
                .build()
                .unwrap();
        let (importer, parse_calls) = TextInputImporter::new(
            descriptor(profile),
            ParserBehavior::ExpectRecordCursor {
                options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text"),
                expected: EXPECTED,
                expected_raw_offset: 2,
                expect_exhausted: false,
            },
        );
        let mut limits = ResourceLimits::default();
        limits.max_decode_work = 8 * 1024;
        let request = request_for(importer, limits);

        let report = read_bytes(&request, bytes)
            .expect("the cursor must not inspect the binary suffix after one text record");

        assert_eq!(parse_calls.load(Ordering::Acquire), 1);
        let decode = report
            .ledger()
            .dimension(ImportDimension::DecodeWork)
            .expect("record conformance must publish decode work");
        assert!(decode.attempted() > 0);
        assert!(decode.attempted() <= 8 * 1024);
        assert!(decode.attempted() >= decode.consumed());
        if bytes.len() > 8 * 1024 {
            if let Some(previous) = bounded_work {
                assert_eq!(decode.attempted(), previous);
            }
            bounded_work = Some(decode.attempted());
        }
    }
}

#[test]
fn record_cursor_accepts_bom_with_diagnostic_without_counting_it_as_line_content() {
    let profile = text_profile(
        TextBomPolicy::AcceptedWithDiagnostic,
        [TextNewline::Lf],
        [TextDecodingMode::RejectInvalid],
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::ExpectRecordCursor {
            options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text"),
            expected: &[ExpectedRecord {
                text: "a",
                raw_start: 3,
                raw_end: 4,
                raw_record_end: 5,
                newline: Some(TextNewline::Lf),
            }],
            expected_raw_offset: 5,
            expect_exhausted: false,
        },
    );
    let mut limits = ResourceLimits::default();
    limits.max_line_bytes = 1;
    let request = request_for(importer, limits);

    let report = read_bytes(&request, b"\xef\xbb\xbfa\n\xff")
        .expect("the BOM must not count against the first record's content limit");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    assert_eq!(report.diagnostics().len(), 1);
    let diagnostic = &report.diagnostics()[0];
    assert_eq!(diagnostic.code().as_str(), ACCEPTED_BOM_CODE);
    assert_eq!(
        diagnostic.byte_range(),
        Some(DiagnosticByteRange::new(0, 3).expect("BOM range must be valid"))
    );
    let location = diagnostic
        .line_column()
        .expect("accepted BOM diagnostic must retain its source location");
    assert_eq!((location.line(), location.column()), (1, 1));
}

#[test]
fn record_cursor_preserves_crlf_across_the_scan_quantum_boundary() {
    // The source-start BOM probe admits three bytes before the 4096-byte scan quantum.
    const CONTENT_BYTES: usize = 4 * 1024 + 2;
    let expected_text: &'static str = Box::leak("a".repeat(CONTENT_BYTES).into_boxed_str());
    let expected: &'static [ExpectedRecord] = Box::leak(
        vec![ExpectedRecord {
            text: expected_text,
            raw_start: 0,
            raw_end: CONTENT_BYTES as u64,
            raw_record_end: CONTENT_BYTES as u64 + 2,
            newline: Some(TextNewline::CrLf),
        }]
        .into_boxed_slice(),
    );
    let mut bytes = expected_text.as_bytes().to_vec();
    bytes.extend_from_slice(b"\r\n\xff");
    let profile = TextProfile::builder(
        TextHardCaps::new(8192, 8192, 8192, 8192, 8192)
            .expect("positive text hard caps must be valid"),
    )
    .source_encodings([TextSourceEncoding::Utf8])
    .bom_policy(TextBomPolicy::Forbidden)
    .newlines([TextNewline::CrLf])
    .lexical_mode(TextLexicalMode::Utf8Document)
    .decoding_modes([TextDecodingMode::RejectInvalid])
    .control_policy(TextControlPolicy::RejectAll)
    .build()
    .expect("test text profile must be valid");
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::ExpectRecordCursor {
            options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text"),
            expected,
            expected_raw_offset: CONTENT_BYTES as u64 + 2,
            expect_exhausted: false,
        },
    );
    let request = request_for(importer, ResourceLimits::default());

    read_bytes(&request, &bytes)
        .expect("a split CRLF must remain one record without inspecting the suffix");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
}

#[test]
fn record_cursor_recovery_locations_advance_across_records() {
    let profile = text_profile(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf],
        [
            TextDecodingMode::RejectInvalid,
            TextDecodingMode::ReplaceInvalidUtf8,
        ],
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::ExpectRecordCursorRecoveries {
            options: TextInputOptions::new(TextDecodingMode::ReplaceInvalidUtf8, "test-text"),
            record_count: 2,
        },
    );
    let request = request_for_with_policies(
        importer,
        ResourceLimits::default(),
        ConformancePolicy::AllowDeclaredRecovery,
        recovery_loss_policy(),
    );

    let report = read_bytes(&request, b"a\nb\xff\n")
        .expect("record recovery must retain the source-level line number");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    assert_replacement_recovery(&report, [(3, 4)]);
    assert_replacement_recovery_locations(&report, [((3, 4), (2, 2))]);
}

#[test]
fn record_cursor_decode_budget_includes_boundary_discovery() {
    let profile = text_profile(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf],
        [TextDecodingMode::RejectInvalid],
        TextControlPolicy::RejectAll,
    );
    let options = TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text");
    let (conformed_importer, _) = TextInputImporter::new(
        descriptor(profile.clone()),
        ParserBehavior::PropagateScopeFailure { options },
    );
    let conformed_request = request_for(conformed_importer, ResourceLimits::default());
    let conformed = read_bytes(&conformed_request, b"a\n")
        .expect("direct conformance must establish the work without record boundary discovery");
    let conformed_work = conformed
        .ledger()
        .dimension(ImportDimension::DecodeWork)
        .expect("direct conformance must publish decode work")
        .attempted();
    let (baseline_importer, _) = TextInputImporter::new(
        descriptor(profile.clone()),
        ParserBehavior::ExpectRecordCursorRecoveries {
            options,
            record_count: 1,
        },
    );
    let baseline_request = request_for(baseline_importer, ResourceLimits::default());
    let baseline = read_bytes(&baseline_request, b"a\n")
        .expect("the baseline must account for boundary discovery and complete record consumption");
    let required = baseline
        .ledger()
        .dimension(ImportDimension::DecodeWork)
        .expect("record consumption must publish decode work")
        .attempted();
    assert!(
        required >= conformed_work + 2,
        "boundary discovery must charge the record bytes in addition to conformance and line views"
    );

    let (exact_importer, _) = TextInputImporter::new(
        descriptor(profile.clone()),
        ParserBehavior::ExpectRecordCursorRecoveries {
            options,
            record_count: 1,
        },
    );
    let mut exact_limits = ResourceLimits::default();
    exact_limits.max_decode_work = required;
    let exact_request = request_for(exact_importer, exact_limits);
    let exact = read_bytes(&exact_request, b"a\n")
        .expect("the measured decode-work budget must allow the complete record");
    assert_eq!(
        exact
            .ledger()
            .dimension(ImportDimension::DecodeWork)
            .expect("the exact budget must retain decode-work evidence")
            .attempted(),
        required
    );
    assert_eq!(exact.ledger().current_live_bytes(), 0);

    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::PropagateRecordCursorFailure { options },
    );
    let mut limits = ResourceLimits::default();
    limits.max_decode_work = required - 1;
    let request = request_for(importer, limits);

    let failure = read_bytes(&request, b"a\n")
        .expect_err("one unit below the measured record work must fail");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    assert!(matches!(
        failure.cause(),
        ImportCause::Scope(abort)
            if matches!(
                abort.cause(),
                ScopeAbortCause::Ledger(LedgerCause::LimitExceeded {
                    dimension: ImportDimension::DecodeWork,
                    limit,
                    ..
                }) if *limit == required - 1
            )
    ));
    let decode = failure
        .ledger()
        .dimension(ImportDimension::DecodeWork)
        .expect("failed record processing must publish decode work");
    assert!(decode.attempted() >= required);
    assert!(decode.consumed() < required);
    assert!(decode.consumed() <= decode.attempted());
    assert_text_storage_released(&failure);
}

#[test]
fn bounded_record_cursor_exhausts_at_its_absolute_end() {
    let profile = text_profile(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf],
        [TextDecodingMode::RejectInvalid],
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::ExpectRecordCursor {
            options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text")
                .with_raw_base(1)
                .with_raw_end(4),
            expected: &[
                ExpectedRecord {
                    text: "a",
                    raw_start: 1,
                    raw_end: 2,
                    raw_record_end: 3,
                    newline: Some(TextNewline::Lf),
                },
                ExpectedRecord {
                    text: "b",
                    raw_start: 3,
                    raw_end: 4,
                    raw_record_end: 4,
                    newline: None,
                },
            ],
            expected_raw_offset: 4,
            expect_exhausted: true,
        },
    );
    let request = request_for(importer, ResourceLimits::default());

    read_bytes(&request, b"xa\nb\xff")
        .expect("the cursor must stop at its configured absolute end");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
}

#[test]
fn record_cursor_enforces_the_complete_selected_raw_range_before_iteration() {
    let profile = text_profile(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf],
        [TextDecodingMode::RejectInvalid],
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::ExpectRecordCursor {
            options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text")
                .with_raw_limit("cursor-raw-bytes", 1),
            expected: &[],
            expected_raw_offset: 0,
            expect_exhausted: false,
        },
    );
    let request = request_for(importer, ResourceLimits::default());

    let failure = read_bytes(&request, b"a\n")
        .expect_err("the cursor must not split a complete selected raw limit across records");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    assert!(matches!(
        failure.cause(),
        ImportCause::Scope(abort)
            if matches!(
                abort.cause(),
                ScopeAbortCause::ResourceLimit {
                    resource: "cursor-raw-bytes",
                    limit: 1,
                }
            )
    ));
    assert_no_decode_work(&failure);
    assert_text_storage_released(&failure);
}

#[test]
fn record_cursor_failure_paths_leave_the_current_record_transactional() {
    let profile = text_profile(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf],
        [TextDecodingMode::RejectInvalid],
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::ExerciseRecordCursorTransactions {
            options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text"),
        },
    );
    let request = request_for(importer, ResourceLimits::default());

    let report = read_bytes(&request, b"a\n\xff\n")
        .expect("panic and conformance failure must leave the current record retryable");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    assert_eq!(report.ledger().current_live_bytes(), 0);
}

#[test]
fn record_cursor_stops_an_overlong_ascii_record_at_the_shared_line_limit() {
    let profile = text_profile_with_lexical(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf],
        [TextDecodingMode::RejectInvalid],
        TextLexicalMode::AsciiOnly,
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::PropagateRecordCursorFailure {
            options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text"),
        },
    );
    let mut limits = ResourceLimits::default();
    limits.max_line_bytes = 4;
    let request = request_for(importer, limits);

    let failure = read_bytes(&request, b"abcdefghijklmnopqrstuvwxyz")
        .expect_err("the cursor must not scan an entire overlong ASCII record");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    assert_scope_resource_limit(&failure, 4);
    assert_bounded_decode_work(&failure, 5);
    assert_text_storage_released(&failure);
}

#[test]
fn record_cursor_line_probe_does_not_reclassify_split_utf8() {
    let profile = text_profile_with_lexical(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf],
        [TextDecodingMode::RejectInvalid],
        TextLexicalMode::AsciiOnly,
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::PropagateRecordCursorFailure {
            options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text"),
        },
    );
    let mut limits = ResourceLimits::default();
    limits.max_line_bytes = 1;
    let request = request_for(importer, limits);

    let failure = read_bytes(&request, b"a\xc3\xa9\n")
        .expect_err("the line limit must win before a probe can split a UTF-8 scalar");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    assert_scope_resource_limit(&failure, 1);
    assert_bounded_decode_work(&failure, 3);
    assert_text_storage_released(&failure);
}

#[test]
fn raw_base_at_source_end_selects_an_empty_suffix() {
    let profile = text_profile(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf],
        [TextDecodingMode::RejectInvalid],
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::ExpectAccepted {
            options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text")
                .with_raw_base(4),
            expected: ExpectedAccepted {
                text: "",
                bom: None,
                lines: &[],
                replacements: &[],
            },
        },
    );
    let request = request_for(importer, ResourceLimits::default());

    let report = read_bytes(&request, b"abcd").expect("the exact source end is a valid suffix");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    assert_eq!(report.ledger().current_live_bytes(), 0);
}

#[test]
fn combined_bom_and_replacement_protocol_is_ordered_and_exactly_once() {
    let profile = text_profile(
        TextBomPolicy::AcceptedWithDiagnostic,
        [TextNewline::Lf],
        [
            TextDecodingMode::RejectInvalid,
            TextDecodingMode::ReplaceInvalidUtf8,
        ],
        TextControlPolicy::RejectAll,
    );
    let options = TextInputOptions::new(TextDecodingMode::ReplaceInvalidUtf8, "test-text");
    let bytes = b"\xef\xbb\xbf\xff";

    for (violation, expected_code) in [
        (
            RecoveryProtocolViolation::ReplacementBeforeBom,
            "text-input-bom-diagnostic-unclassified",
        ),
        (
            RecoveryProtocolViolation::BomTwice,
            "text-input-bom-diagnostic-overclassified",
        ),
        (
            RecoveryProtocolViolation::ReplacementTwice,
            "text-input-replacement-overclassified",
        ),
    ] {
        let (importer, parse_calls) = TextInputImporter::new(
            descriptor(profile.clone()),
            ParserBehavior::ExpectRecoveryProtocolFailure { options, violation },
        );
        let request = request_for_with_policies(
            importer,
            ResourceLimits::default(),
            ConformancePolicy::AllowDeclaredRecovery,
            recovery_loss_policy(),
        );
        let failure = read_bytes(&request, bytes)
            .expect_err("invalid recovery protocol ordering must prevent parse success");

        assert_eq!(parse_calls.load(Ordering::Acquire), 1);
        assert_scope_descriptor_contract(&failure, expected_code);
    }

    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::PropagateScopeFailure { options },
    );
    let request = request_for_with_policies(
        importer,
        ResourceLimits::default(),
        ConformancePolicy::AllowDeclaredRecovery,
        recovery_loss_policy(),
    );
    let report = read_bytes(&request, bytes)
        .expect("the ordered recovery protocol must preserve parse success");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    assert_eq!(report.diagnostics().len(), 2);
    assert_eq!(report.diagnostics()[0].code().as_str(), ACCEPTED_BOM_CODE);
    assert_eq!(
        report.diagnostics()[0].byte_range(),
        Some(DiagnosticByteRange::new(0, 3).expect("BOM range must be valid"))
    );
    assert_eq!(
        report.diagnostics()[1].code().as_str(),
        INVALID_UTF8_REPLACEMENT_CODE
    );
    assert_eq!(
        report.diagnostics()[1].byte_range(),
        Some(DiagnosticByteRange::new(3, 4).expect("replacement range must be valid"))
    );
    assert_eq!(report.loss_evidence().len(), 1);
    assert_eq!(
        report.loss_evidence()[0].raw_range(),
        Some(DiagnosticByteRange::new(3, 4).expect("replacement range must be valid"))
    );
}

#[test]
fn callback_failure_precedes_pending_bom_and_replacement_obligations() {
    let profile = text_profile(
        TextBomPolicy::AcceptedWithDiagnostic,
        [TextNewline::Lf],
        [
            TextDecodingMode::RejectInvalid,
            TextDecodingMode::ReplaceInvalidUtf8,
        ],
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::CallbackFailureWithPendingObligations {
            options: TextInputOptions::new(TextDecodingMode::ReplaceInvalidUtf8, "test-text"),
        },
    );
    let request = request_for(importer, ResourceLimits::default());

    let failure = read_bytes(&request, b"\xef\xbb\xbf\xff")
        .expect_err("the callback failure must outrank unfinished recovery obligations");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    let ImportCause::Format(format) = failure.cause() else {
        panic!("the callback failure must remain format-owned")
    };
    assert_eq!(format.code(), FORMAT_FAILURE_CODE);
    assert!(failure.diagnostics().is_empty());
    assert!(failure.loss_evidence().is_empty());
    assert_eq!(failure.ledger().current_live_bytes(), 0);
}

#[test]
fn text_profile_declaration_violations_are_structured_without_storage() {
    for (descriptor, options, expected_kind) in [
        (
            binary_descriptor(),
            TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text"),
            TextConformanceViolationKind::MissingTextProfile,
        ),
        (
            descriptor(text_profile(
                TextBomPolicy::Forbidden,
                [TextNewline::Lf],
                [TextDecodingMode::RejectInvalid],
                TextControlPolicy::RejectAll,
            )),
            TextInputOptions::new(TextDecodingMode::ReplaceInvalidUtf8, "test-text"),
            TextConformanceViolationKind::DecodingModeNotDeclared,
        ),
    ] {
        let (importer, parse_calls) = TextInputImporter::new(
            descriptor,
            ParserBehavior::ExpectRejected {
                options,
                expected_kind,
                expected_range: None,
            },
        );
        let request = request_for(importer, ResourceLimits::default());

        let failure = read_bytes(&request, b"abc")
            .expect_err("text profile declaration violation must remain format-owned");

        assert_eq!(parse_calls.load(Ordering::Acquire), 1);
        assert_format_violation(&failure);
        assert_no_decode_work(&failure);
    }
}

#[test]
fn record_cursor_validates_text_profile_before_bom_or_record_scanning() {
    for (descriptor, options, expected_kind) in [
        (
            binary_descriptor(),
            TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text"),
            TextConformanceViolationKind::MissingTextProfile,
        ),
        (
            descriptor(text_profile(
                TextBomPolicy::Forbidden,
                [TextNewline::Lf],
                [TextDecodingMode::RejectInvalid],
                TextControlPolicy::RejectAll,
            )),
            TextInputOptions::new(TextDecodingMode::ReplaceInvalidUtf8, "test-text"),
            TextConformanceViolationKind::DecodingModeNotDeclared,
        ),
    ] {
        let (importer, parse_calls) = TextInputImporter::new(
            descriptor,
            ParserBehavior::ExpectRecordCursorRejected {
                options,
                expected_kind,
            },
        );
        let request = request_for(importer, ResourceLimits::default());

        let report = read_bytes(&request, b"\xef\xbb\xbfline\n")
            .expect("declaration rejection must precede the forbidden BOM fast path");

        assert_eq!(parse_calls.load(Ordering::Acquire), 1);
        for dimension in [
            ImportDimension::DecodeWork,
            ImportDimension::DecodedTextBytes,
            ImportDimension::LineIndexBytes,
        ] {
            if let Some(evidence) = report.ledger().dimension(dimension) {
                assert_eq!(evidence.attempted(), 0);
                assert_eq!(evidence.peak_live_bytes(), 0);
            }
        }
        assert_eq!(report.ledger().current_live_bytes(), 0);
    }
}

#[test]
fn text_raw_limit_fails_before_decoded_storage_is_exposed() {
    let profile = text_profile(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf],
        [TextDecodingMode::RejectInvalid],
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::PropagateScopeFailure {
            options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text")
                .with_raw_limit("test-text-raw-bytes", 5),
        },
    );
    let request = request_for(importer, ResourceLimits::default());

    let failure = read_bytes(&request, b"abcdef")
        .expect_err("text raw surface cap must fail inside the parser scope");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    assert_scope_resource_limit(&failure, 5);
    assert_text_storage_released(&failure);
}

#[test]
fn borrowed_text_enforces_the_logical_decoded_limit_at_one_byte_over() {
    let profile = text_profile(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf],
        [TextDecodingMode::RejectInvalid],
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::PropagateScopeFailure {
            options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text"),
        },
    );
    let mut limits = ResourceLimits::default();
    limits.max_decoded_utf8_bytes = 4;
    let exact = import_text_shape(
        b"abcd",
        TextDecodingMode::RejectInvalid,
        1,
        0,
        limits.clone(),
    )
    .expect("borrowed text must accept the exact logical decoded limit");
    if let Some(evidence) = exact.ledger().dimension(ImportDimension::DecodedTextBytes) {
        assert_eq!(evidence.peak_live_bytes(), 0);
    }
    assert_eq!(exact.ledger().current_live_bytes(), 0);
    let request = request_for(importer, limits);

    let failure =
        read_bytes(&request, b"abcde").expect_err("decoded text cap must reject the input");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    assert_scope_resource_limit(&failure, 4);
    assert_bounded_decode_work(&failure, 5);
    assert_text_storage_released(&failure);
}

#[test]
fn line_byte_limit_fails_after_budgeted_scan_without_partial_text_storage() {
    let profile = text_profile(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf],
        [TextDecodingMode::RejectInvalid],
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::PropagateScopeFailure {
            options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text"),
        },
    );
    let mut limits = ResourceLimits::default();
    limits.max_line_bytes = 3;
    let request = request_for(importer, limits);

    let failure = read_bytes(&request, b"abcd\n")
        .expect_err("line byte cap must reject an overlong raw line");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    assert_scope_resource_limit(&failure, 3);
    assert_bounded_decode_work(&failure, 5);
    assert_text_storage_released(&failure);
}

#[test]
fn text_profile_violations_are_structured_and_release_text_storage() {
    for (bytes, decoding_mode, expected_kind, expected_range) in [
        (
            b"\xef\xbb\xbfa".as_slice(),
            TextDecodingMode::RejectInvalid,
            TextConformanceViolationKind::ForbiddenBom,
            Some((0, 3)),
        ),
        (
            b"a\rb".as_slice(),
            TextDecodingMode::RejectInvalid,
            TextConformanceViolationKind::UnsupportedNewline,
            Some((1, 2)),
        ),
        (
            b"a\0b".as_slice(),
            TextDecodingMode::RejectInvalid,
            TextConformanceViolationKind::ForbiddenControl,
            Some((1, 2)),
        ),
        (
            b"a\xffb".as_slice(),
            TextDecodingMode::RejectInvalid,
            TextConformanceViolationKind::InvalidUtf8,
            Some((1, 2)),
        ),
        (
            b"\xff\n\0".as_slice(),
            TextDecodingMode::ReplaceInvalidUtf8,
            TextConformanceViolationKind::ForbiddenControl,
            Some((2, 3)),
        ),
    ] {
        let profile = text_profile(
            TextBomPolicy::Forbidden,
            [TextNewline::Lf],
            [
                TextDecodingMode::RejectInvalid,
                TextDecodingMode::ReplaceInvalidUtf8,
            ],
            TextControlPolicy::RejectAll,
        );
        let (importer, parse_calls) = TextInputImporter::new(
            descriptor(profile),
            ParserBehavior::ExpectRejected {
                options: TextInputOptions::new(decoding_mode, "test-text"),
                expected_kind,
                expected_range,
            },
        );
        let request = request_for(importer, ResourceLimits::default());

        let failure = read_bytes(&request, bytes)
            .expect_err("text profile violation must be reported by the format");

        assert_eq!(parse_calls.load(Ordering::Acquire), 1);
        assert_format_violation(&failure);
        assert_bounded_decode_work(&failure, bytes.len() as u64);
        if decoding_mode == TextDecodingMode::ReplaceInvalidUtf8 {
            let metadata = failure
                .ledger()
                .dimension(ImportDimension::LineIndexBytes)
                .expect("the replacement must acquire metadata before the later violation");
            assert!(metadata.peak_live_bytes() > 0);
            assert_eq!(metadata.current_live_bytes(), 0);
        }
    }
}

#[test]
fn ascii_only_rejects_non_ascii_with_shifted_raw_range() {
    let profile = text_profile_with_lexical(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf],
        [TextDecodingMode::RejectInvalid],
        TextLexicalMode::AsciiOnly,
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::ExpectRejected {
            options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text")
                .with_raw_base(20),
            expected_kind: TextConformanceViolationKind::NonAscii,
            expected_range: Some((23, 24)),
        },
    );
    let request = request_for(importer, ResourceLimits::default());
    let mut bytes = vec![b'x'; 20];
    bytes.extend_from_slice(b"caf\xc3\xa9");

    let failure = read_bytes(&request, &bytes)
        .expect_err("ASCII-only text profile must reject the first non-ASCII byte");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    assert_format_violation(&failure);
    assert_bounded_decode_work(&failure, 5);
}

#[test]
fn ascii_only_reports_invalid_utf8_before_non_ascii_classification() {
    let profile = text_profile_with_lexical(
        TextBomPolicy::Forbidden,
        [TextNewline::Lf],
        [TextDecodingMode::RejectInvalid],
        TextLexicalMode::AsciiOnly,
        TextControlPolicy::RejectAll,
    );
    let (importer, parse_calls) = TextInputImporter::new(
        descriptor(profile),
        ParserBehavior::ExpectRejected {
            options: TextInputOptions::new(TextDecodingMode::RejectInvalid, "test-text"),
            expected_kind: TextConformanceViolationKind::InvalidUtf8,
            expected_range: Some((3, 4)),
        },
    );
    let request = request_for(importer, ResourceLimits::default());

    let failure = read_bytes(&request, b"caf\xff")
        .expect_err("ASCII-only text must distinguish invalid UTF-8 from valid non-ASCII text");

    assert_eq!(parse_calls.load(Ordering::Acquire), 1);
    assert_format_violation(&failure);
    assert_bounded_decode_work(&failure, 4);
}

#[test]
fn valid_text_lines_do_not_consume_the_replacement_metadata_budget() {
    for decoding_mode in [
        TextDecodingMode::RejectInvalid,
        TextDecodingMode::ReplaceInvalidUtf8,
    ] {
        let mut limits = ResourceLimits::default();
        limits.max_line_index_bytes = 0;
        let report = import_text_shape(b"a\nb\nc\nd\ne", decoding_mode, 5, 0, limits)
            .expect("valid lines must not require replacement metadata or a line directory");

        assert_eq!(line_index_peak(&report), 0);
        assert_eq!(report.ledger().current_live_bytes(), 0);
    }
}

#[test]
fn replacement_metadata_growth_budget_is_exact() {
    for (label, bytes, line_count, replacement_count) in [
        (
            "five-replacements",
            b"\xff\xff\xff\xff\xff".as_slice(),
            1,
            5,
        ),
        (
            "five-lines-and-replacements",
            b"\xff\n\xff\n\xff\n\xff\n\xff".as_slice(),
            5,
            5,
        ),
    ] {
        let baseline = import_text_shape(
            bytes,
            TextDecodingMode::ReplaceInvalidUtf8,
            line_count,
            replacement_count,
            ResourceLimits::default(),
        )
        .unwrap_or_else(|failure| panic!("{label} baseline failed: {failure:?}"));
        let required = line_index_peak(&baseline);
        assert!(required > 0, "{label} must allocate replacement metadata");

        let mut exact_limits = ResourceLimits::default();
        exact_limits.max_line_index_bytes = required;
        let exact = import_text_shape(
            bytes,
            TextDecodingMode::ReplaceInvalidUtf8,
            line_count,
            replacement_count,
            exact_limits,
        )
        .unwrap_or_else(|failure| panic!("{label} exact budget failed: {failure:?}"));
        assert_eq!(line_index_peak(&exact), required);

        let mut insufficient_limits = ResourceLimits::default();
        insufficient_limits.max_line_index_bytes = required - 1;
        let failure = import_text_shape(
            bytes,
            TextDecodingMode::ReplaceInvalidUtf8,
            line_count,
            replacement_count,
            insufficient_limits,
        )
        .expect_err("one byte below the exact replacement metadata budget must fail");
        assert!(
            matches!(failure.cause(), ImportCause::Scope(abort) if matches!(
                abort.cause(), ScopeAbortCause::Ledger(LedgerCause::LimitExceeded {
                    dimension: ImportDimension::LineIndexBytes,
                    class: baozi_operation::CounterClass::Live,
                    value,
                    limit,
                }) if *value == required && *limit == required - 1
            )),
            "{failure:?}"
        );
        assert_text_storage_released(&failure);
    }
}
