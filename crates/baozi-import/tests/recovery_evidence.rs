mod support;

use baozi_core::FormatId;
use baozi_import::{
    CapabilityStatus, CauseOwner, CompiledOptions, ConformancePolicy, DetectionOutcome,
    DetectionResult, DetectionScope, DiagnosticByteRange, DiagnosticCode, Format, FormatCapability,
    FormatDescriptor, FormatEncoding, FormatFailureDetailSink, FormatFailureEvidenceProducer,
    ImportCause, ImportConfigOverlay, ImportDimension, ImportFailure, ImportLossDisposition,
    ImportLossKind, ImportLossSubject, ImportOperationControl, ImportPlan, ImportProgressPhase,
    ImportProgressUnit, ImportReport, ImportRequest, ImportRequestLayer, ImportResult,
    ImportTerminalCause, ImportTerminalFailureClass, LossPolicy, NoFormatOptions,
    OptionCompileError, OptionCompileLimits, ParseContext, ParseResult, ReadConfidence, ReadHint,
    RegistryBuildLimits, RegistryBuildScope, RegistryBuilder, ResourceLimits,
    ResourceLimitsOverlay, SceneValidationError, ScopeAbortCause, TextBomPolicy, TextControlPolicy,
    TextDecodingMode, TextHardCaps, TextLexicalMode, TextNewline, TextProfile, TextSourceEncoding,
};
use baozi_io::AssetPath;
use baozi_operation::{CancellationToken, ProgressDecision};
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

const SOURCE: &str = "scene.recovery";
const SOURCE_BYTES: &[u8] = b"abcdef";
const RECOVERY_CODE: &str = "test.recovered_token";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RecoveryExit {
    Success,
    FormatFailure,
    AuthoringRejection,
    Cancellation,
}

struct RecoveryImporter {
    exit: RecoveryExit,
    cancellation: Option<CancellationToken>,
}

impl Format for RecoveryImporter {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor::builder(
            FormatId::new("dev.baozi.test.recovery-evidence").unwrap(),
            "Recovery Evidence",
        )
        .extensions(["recovery"])
        .encoding(FormatEncoding::Text)
        .text_profile(recovery_text_profile())
        .capabilities([(FormatCapability::Geometry, CapabilityStatus::Supported)])
        .build()
        .unwrap()
    }

    fn detect(
        &self,
        _probe: &baozi_import::Probe<'_>,
        _hint: &ReadHint,
        _scope: &mut DetectionScope<'_, '_>,
    ) -> DetectionResult<DetectionOutcome> {
        Ok(DetectionOutcome::Match(ReadConfidence::Certain))
    }

    fn parse(&self, _options: &Self::Options, scope: &mut ParseContext<'_, '_>) -> ParseResult<()> {
        let services = &mut *scope;
        let source = services.diagnostic_source();
        services.record_format_recovery(
            DiagnosticCode::new(RECOVERY_CODE).unwrap(),
            source,
            DiagnosticByteRange::new(1, 4).unwrap(),
            format_args!("recovered malformed token"),
        )?;

        match self.exit {
            RecoveryExit::Success => support::submit_minimal_scene(scope),
            RecoveryExit::FormatFailure => Err(scope.format_failure(TestFormatFailure)),
            RecoveryExit::AuthoringRejection => support::submit_invalid_parent_scene(scope),
            RecoveryExit::Cancellation => {
                self.cancellation
                    .as_ref()
                    .expect("cancellation token")
                    .cancel();
                scope.poll()?;
                unreachable!("cancelled recovery import must stop at the scope boundary")
            }
        }
    }
}

fn recovery_text_profile() -> TextProfile {
    TextProfile::builder(
        TextHardCaps::new(
            1024 * 1024,
            1024 * 1024,
            1024 * 1024,
            1024 * 1024,
            1024 * 1024,
        )
        .expect("valid recovery fixture hard caps"),
    )
    .source_encodings([TextSourceEncoding::Utf8])
    .bom_policy(TextBomPolicy::Forbidden)
    .newlines([TextNewline::Lf])
    .lexical_mode(TextLexicalMode::Utf8Document)
    .decoding_modes([
        TextDecodingMode::RejectInvalid,
        TextDecodingMode::ReplaceInvalidUtf8,
    ])
    .control_policy(TextControlPolicy::AllowHorizontalTab)
    .build()
    .expect("valid recovery fixture text profile")
}

#[derive(Debug)]
struct TestFormatFailure;

impl fmt::Display for TestFormatFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("test format failure after recovery")
    }
}

impl std::error::Error for TestFormatFailure {}

impl FormatFailureEvidenceProducer for TestFormatFailure {
    fn code(&self) -> &'static str {
        "test.failure_after_recovery"
    }

    fn visit_details(&self, _sink: &mut dyn FormatFailureDetailSink) {}
}

#[allow(
    clippy::result_large_err,
    reason = "recovery contract assertions inspect complete bounded import failure evidence"
)]
fn operation_result<T>(result: ImportResult<T>) -> Result<T, ImportFailure> {
    match result {
        Ok(value) => Ok(value),
        Err(error) => match error.into_operation_failure() {
            Ok(failure) => Err(failure),
            Err(source) => panic!("recovery test failed before session creation: {source}"),
        },
    }
}

fn request_for(
    exit: RecoveryExit,
    cancellation: Option<CancellationToken>,
    conformance: ConformancePolicy,
    loss_policy: LossPolicy,
    limits: ResourceLimits,
) -> ImportPlan {
    let mut registry = RegistryBuilder::new();
    registry
        .register(RecoveryImporter { exit, cancellation })
        .unwrap();
    let snapshot = registry.freeze(RegistryBuildLimits::default()).unwrap();
    let config = ImportConfigOverlay::default()
        .with_resource_limits(ResourceLimitsOverlay::from_limits(limits))
        .with_conformance_policy(conformance)
        .with_loss_policy(loss_policy);
    snapshot
        .plan(
            &ImportRequest::from_layers(
                ImportRequestLayer::default(),
                ImportRequestLayer::new(config),
            ),
            OptionCompileLimits::default(),
        )
        .unwrap()
}

fn recovery_loss_policy() -> LossPolicy {
    LossPolicy::preserve_or_fail().allow(ImportLossKind::FormatRecovery)
}

#[allow(
    clippy::result_large_err,
    reason = "recovery contract assertions inspect complete bounded import failure evidence"
)]
fn run(
    exit: RecoveryExit,
    cancellation: Option<CancellationToken>,
    conformance: ConformancePolicy,
    loss_policy: LossPolicy,
    limits: ResourceLimits,
) -> Result<ImportReport, ImportFailure> {
    let request = request_for(exit, cancellation.clone(), conformance, loss_policy, limits);
    let control = cancellation.map_or_else(ImportOperationControl::default, |token| {
        ImportOperationControl::default().with_cancellation(token)
    });
    operation_result(request.read_bytes(AssetPath::new(SOURCE).unwrap(), SOURCE_BYTES, control))
}

fn assert_recovery_evidence(
    evidence: &[baozi_import::ImportLossEvidence],
    disposition: ImportLossDisposition,
) {
    assert_eq!(evidence.len(), 1);
    let evidence = &evidence[0];
    assert_eq!(evidence.kind(), ImportLossKind::FormatRecovery);
    assert_eq!(evidence.subject(), ImportLossSubject::FormatRecovery);
    assert_eq!(evidence.code().as_str(), RECOVERY_CODE);
    assert_eq!(evidence.source().as_str(), SOURCE);
    assert_eq!(
        evidence.raw_range(),
        Some(DiagnosticByteRange::new(1, 4).unwrap())
    );
    assert_eq!(evidence.disposition(), disposition);
}

#[test]
fn authorized_recovery_is_published_with_ordered_diagnostic_and_loss_evidence() {
    let report = run(
        RecoveryExit::Success,
        None,
        ConformancePolicy::AllowDeclaredRecovery,
        recovery_loss_policy(),
        ResourceLimits::default(),
    )
    .expect("authorized recovery must publish");

    assert_recovery_evidence(report.loss_evidence(), ImportLossDisposition::Applied);
    assert_eq!(report.diagnostics().len(), 1);
    assert_eq!(report.diagnostics()[0].code().as_str(), RECOVERY_CODE);
    assert_eq!(
        report.diagnostics()[0].byte_range(),
        Some(DiagnosticByteRange::new(1, 4).unwrap())
    );
    let (scene, evidence) = report.into_parts();
    drop(scene);
    assert_eq!(evidence.source().as_str(), SOURCE);
}

#[test]
fn final_observer_cancellation_rolls_back_output_and_retains_recovery_evidence() {
    let request = request_for(
        RecoveryExit::Success,
        None,
        ConformancePolicy::AllowDeclaredRecovery,
        recovery_loss_policy(),
        ResourceLimits::default(),
    );
    let final_events = Arc::new(AtomicUsize::new(0));
    let observed_final_events = Arc::clone(&final_events);
    let control = ImportOperationControl::default().with_progress_observer(
        move |event: baozi_operation::ProgressEvent<ImportProgressPhase, ImportProgressUnit>| {
            if event.phase() == ImportProgressPhase::Finalize {
                observed_final_events.fetch_add(1, Ordering::AcqRel);
                ProgressDecision::Cancel
            } else {
                ProgressDecision::Continue
            }
        },
    );

    let failure = operation_result(request.read_bytes(
        AssetPath::new(SOURCE).unwrap(),
        SOURCE_BYTES,
        control,
    ))
    .expect_err("final observer cancellation must roll back publication");

    assert_eq!(final_events.load(Ordering::Acquire), 1);
    assert_eq!(failure.source_identity().as_str(), SOURCE);
    assert_recovery_evidence(failure.loss_evidence(), ImportLossDisposition::Applied);
    assert_eq!(failure.diagnostics().len(), 1);
    assert_eq!(failure.diagnostics()[0].code().as_str(), RECOVERY_CODE);
    assert!(failure.resource_usage().peak_live_bytes() > 0);
}

#[test]
fn common_policies_reject_recovery_after_retaining_the_typed_disposition() {
    for (conformance, loss_policy, expected) in [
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
        let failure = run(
            RecoveryExit::Success,
            None,
            conformance,
            loss_policy,
            ResourceLimits::default(),
        )
        .expect_err("common policy must reject recovery");

        assert_recovery_evidence(failure.loss_evidence(), expected);
        assert_eq!(failure.diagnostics().len(), 1);
        let ImportCause::Scope(abort) = failure.cause() else {
            panic!("policy rejection must remain a scope-owned import cause")
        };
        assert_eq!(abort.owner(), CauseOwner::Import);
        match expected {
            ImportLossDisposition::RejectedByConformance => assert!(matches!(
                abort.cause(),
                ScopeAbortCause::FormatRecoveryRejectedByConformance { code }
                    if code.as_str() == RECOVERY_CODE
            )),
            ImportLossDisposition::RejectedByLossPolicy => assert!(matches!(
                abort.cause(),
                ScopeAbortCause::FormatRecoveryRejectedByLossPolicy { code }
                    if code.as_str() == RECOVERY_CODE
            )),
            ImportLossDisposition::Applied => unreachable!(),
        }
    }
}

#[test]
fn later_format_authoring_rejection_and_cancellation_retain_recovery_evidence() {
    for exit in [
        RecoveryExit::FormatFailure,
        RecoveryExit::AuthoringRejection,
        RecoveryExit::Cancellation,
    ] {
        let cancellation = (exit == RecoveryExit::Cancellation).then(CancellationToken::new);
        let failure = run(
            exit,
            cancellation,
            ConformancePolicy::AllowDeclaredRecovery,
            recovery_loss_policy(),
            ResourceLimits::default(),
        )
        .expect_err("the injected post-recovery failure must remain terminal");

        assert_recovery_evidence(failure.loss_evidence(), ImportLossDisposition::Applied);
        assert_eq!(failure.diagnostics().len(), 1);
        match (exit, failure.cause()) {
            (RecoveryExit::FormatFailure, ImportCause::Format(_))
            | (RecoveryExit::Cancellation, ImportCause::Scope(_)) => {}
            (
                RecoveryExit::AuthoringRejection,
                ImportCause::SceneValidation(SceneValidationError::ParentOutOfRange {
                    node: 1,
                    parent: 2,
                    node_count: 2,
                }),
            ) => {
                let ImportTerminalCause::Failure(terminal) =
                    failure.resource_usage().terminal_cause()
                else {
                    panic!("canonical authoring rejection must retain terminal failure evidence");
                };
                assert_eq!(terminal.class(), ImportTerminalFailureClass::Requested);
            }
            _ => panic!("{exit:?}: wrong terminal cause: {:?}", failure.cause()),
        }
    }
}

#[test]
fn recovery_and_loss_evidence_limits_accept_exact_values_and_reject_excess() {
    let mut admitted_bytes = 0;
    let mut exact_evidence_bytes = None;
    for _ in 0..4 {
        let mut limits = ResourceLimits::default();
        limits.max_loss_evidence_bytes = admitted_bytes;
        match run(
            RecoveryExit::Success,
            None,
            ConformancePolicy::AllowDeclaredRecovery,
            recovery_loss_policy(),
            limits,
        ) {
            Ok(report) => {
                assert_recovery_evidence(report.loss_evidence(), ImportLossDisposition::Applied);
                exact_evidence_bytes = Some(admitted_bytes);
                break;
            }
            Err(failure) => {
                let ImportCause::Scope(abort) = failure.cause() else {
                    panic!("expected evidence byte admission failure: {failure:?}");
                };
                let ScopeAbortCause::Ledger(baozi_import::LedgerCause::LimitExceeded {
                    dimension: ImportDimension::LossEvidenceBytes,
                    value,
                    limit,
                    ..
                }) = abort.cause()
                else {
                    panic!("expected original evidence byte limit: {failure:?}");
                };
                assert_eq!(*limit, admitted_bytes);
                assert!(*value > admitted_bytes);
                admitted_bytes = *value;
            }
        }
    }
    let exact_evidence_bytes =
        exact_evidence_bytes.expect("one recovery has bounded source and evidence admissions");
    assert!(exact_evidence_bytes > 0);

    let mut exact = ResourceLimits::default();
    exact.max_attempted_recoveries = 1;
    exact.max_loss_evidence = 1;
    exact.max_attempted_recovery_bytes = 3;
    exact.max_loss_evidence_bytes = exact_evidence_bytes;
    run(
        RecoveryExit::Success,
        None,
        ConformancePolicy::AllowDeclaredRecovery,
        recovery_loss_policy(),
        exact.clone(),
    )
    .expect("exact recovery and evidence limits must pass");

    enum Excess {
        AttemptedCount,
        StoredCount,
        RawBytes,
        StoredBytes,
    }
    for excess_kind in [
        Excess::AttemptedCount,
        Excess::StoredCount,
        Excess::RawBytes,
        Excess::StoredBytes,
    ] {
        let mut excess = exact.clone();
        let (dimension, expected_limit) = match excess_kind {
            Excess::AttemptedCount => {
                excess.max_attempted_recoveries = 0;
                (ImportDimension::RecoveryCount, 0)
            }
            Excess::StoredCount => {
                excess.max_loss_evidence = 0;
                (ImportDimension::LossEvidenceCount, 0)
            }
            Excess::RawBytes => {
                excess.max_attempted_recovery_bytes = 2;
                (ImportDimension::RecoveryRawBytes, 2)
            }
            Excess::StoredBytes => {
                excess.max_loss_evidence_bytes = exact_evidence_bytes - 1;
                (ImportDimension::LossEvidenceBytes, exact_evidence_bytes - 1)
            }
        };
        let failure = run(
            RecoveryExit::Success,
            None,
            ConformancePolicy::AllowDeclaredRecovery,
            recovery_loss_policy(),
            excess,
        )
        .expect_err("one recovery or evidence unit beyond the limit must fail");
        assert!(matches!(
            failure.cause(),
            ImportCause::Scope(abort)
                if matches!(
                    abort.cause(),
                    ScopeAbortCause::Ledger(baozi_import::LedgerCause::LimitExceeded {
                        dimension: rejected,
                        value,
                        limit,
                        ..
                    }) if *rejected == dimension && *limit == expected_limit && *value > *limit
                )
        ));
    }
}
