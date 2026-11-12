mod support;

use baozi_core::FormatId;
use baozi_import::{
    CapabilityStatus, CauseOwner, CompiledOptions, DetectionOutcome, DetectionResult,
    DetectionScope, DiagnosticCode, Format, FormatCapability, FormatDescriptor, FormatEncoding,
    FormatFailureDetailSink, FormatFailureEvidenceProducer, ImportCause, ImportConfigOverlay,
    ImportDimension, ImportFailure, ImportLossDisposition, ImportLossKind, ImportLossSubject,
    ImportOperationControl, ImportPlan, ImportReport, ImportRequest, ImportRequestLayer,
    ImportResult, LossPolicy, NoFormatOptions, OptionCompileError, OptionCompileLimits,
    ParseContext, ParseResult, ReadConfidence, ReadHint, RegistryBuildLimits, RegistryBuildScope,
    RegistryBuilder, ResourceLimits, ResourceLimitsOverlay, ScopeAbortCause,
    SourceScopeDisposition, SourceScopeEntityKind, SourceScopeSelectionOutcome,
    SourceScopeSelectionRequest,
};
use baozi_io::AssetPath;
use baozi_operation::{CancellationOrigin, CancellationToken, ControlCause};
use std::fmt;

const SOURCE: &str = "scene.scope";
const SOURCE_SEMANTIC_LOSS_CODE: &str = "test.source_channel_omitted";

fn selection_outcome() -> SourceScopeSelectionOutcome {
    SourceScopeSelectionOutcome::parentless_node_projection(AssetPath::new(SOURCE).unwrap())
}

#[derive(Debug, Clone, Copy)]
enum Exit {
    NoRecord,
    Success,
    TypedSuccess,
    LightSuccess,
    FailureAfterRecord,
    Duplicate,
}

struct ScopeImporter {
    exit: Exit,
    entities: u64,
}

struct SourceSemanticLossImporter;

struct SelectionImporter {
    requested: SourceScopeSelectionRequest,
    actual_scene: Option<u64>,
    document: &'static str,
    fail_after_record: bool,
}

impl Format for SelectionImporter {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        ScopeImporter {
            exit: Exit::Success,
            entities: 0,
        }
        .descriptor()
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
        let document = AssetPath::new(self.document).unwrap();
        let actual = match self.actual_scene {
            Some(index) => SourceScopeSelectionOutcome::declared_scene(document, index),
            None => SourceScopeSelectionOutcome::parentless_node_projection(document),
        };
        let mut builder = context.source_scope_builder(self.requested, actual)?;
        builder.count(
            context,
            SourceScopeEntityKind::Scene,
            SourceScopeDisposition::Selected,
            1,
        )?;
        let record = builder.finish(context)?;
        context.record_source_scope(record)?;
        if self.fail_after_record {
            return Err(context.format_failure(TestFormatFailure));
        }
        support::submit_minimal_scene(context)
    }
}

impl Format for SourceSemanticLossImporter {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor::builder(
            FormatId::new("dev.baozi.test.source-semantic-loss").unwrap(),
            "Source Semantic Loss",
        )
        .extensions(["scope"])
        .encoding(FormatEncoding::Binary)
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

    fn parse(
        &self,
        _options: &Self::Options,
        context: &mut ParseContext<'_, '_>,
    ) -> ParseResult<()> {
        context.record_source_semantic_loss(
            DiagnosticCode::new(SOURCE_SEMANTIC_LOSS_CODE).unwrap(),
            SourceScopeEntityKind::AnimationChannel,
            "/animations/3/channels/5",
            |details| {
                details.unsigned("animation_index", 3);
                details.unsigned("channel_index", 5);
            },
            format_args!("omitted one source animation channel"),
        )?;
        support::submit_minimal_scene(context)
    }
}

impl Format for ScopeImporter {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor::builder(
            FormatId::new("dev.baozi.test.source-scope").unwrap(),
            "Source Scope",
        )
        .extensions(["scope"])
        .encoding(FormatEncoding::Binary)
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

    fn parse(
        &self,
        _options: &Self::Options,
        context: &mut ParseContext<'_, '_>,
    ) -> ParseResult<()> {
        match self.exit {
            Exit::NoRecord => {}
            Exit::TypedSuccess => record_typed(context)?,
            Exit::LightSuccess => record_lights(context, self.entities)?,
            Exit::Success | Exit::FailureAfterRecord | Exit::Duplicate => {
                record(context, self.entities)?;
                match self.exit {
                    Exit::FailureAfterRecord => {
                        return Err(context.format_failure(TestFormatFailure));
                    }
                    Exit::Duplicate => {
                        record(context, 2)?;
                        unreachable!("the sealed source-scope slot must reject a duplicate")
                    }
                    _ => {}
                }
            }
        }
        support::submit_minimal_scene(context)
    }
}

struct CancelBeforeCountImporter {
    cancellation: CancellationToken,
}

impl Format for CancelBeforeCountImporter {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor::builder(
            FormatId::new("dev.baozi.test.source-scope-cancellation").unwrap(),
            "Source Scope Cancellation",
        )
        .extensions(["scope"])
        .encoding(FormatEncoding::Binary)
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

    fn parse(
        &self,
        _options: &Self::Options,
        context: &mut ParseContext<'_, '_>,
    ) -> ParseResult<()> {
        let mut builder = context.source_scope_builder(
            SourceScopeSelectionRequest::DocumentDefault,
            selection_outcome(),
        )?;
        self.cancellation.cancel();
        builder.count(
            context,
            SourceScopeEntityKind::Scene,
            SourceScopeDisposition::Selected,
            0,
        )?;
        unreachable!("a zero count must still observe cancellation")
    }
}

fn record(scope: &mut ParseContext<'_, '_>, entities: u64) -> ParseResult<()> {
    let mut builder = scope.source_scope_builder(
        SourceScopeSelectionRequest::DocumentDefault,
        selection_outcome(),
    )?;
    builder.count(
        scope,
        SourceScopeEntityKind::Scene,
        SourceScopeDisposition::Selected,
        entities.min(1),
    )?;
    builder.count(
        scope,
        SourceScopeEntityKind::Scene,
        SourceScopeDisposition::Omitted,
        entities.saturating_sub(1),
    )?;
    let record = builder.finish(scope)?;
    scope.record_source_scope(record)
}

fn record_typed(scope: &mut ParseContext<'_, '_>) -> ParseResult<()> {
    let mut builder = scope.source_scope_builder(
        SourceScopeSelectionRequest::DocumentDefault,
        selection_outcome(),
    )?;
    for (kind, disposition, count) in [
        (
            SourceScopeEntityKind::Scene,
            SourceScopeDisposition::Selected,
            1,
        ),
        (
            SourceScopeEntityKind::Node,
            SourceScopeDisposition::Omitted,
            3,
        ),
        (
            SourceScopeEntityKind::Mesh,
            SourceScopeDisposition::Selected,
            2,
        ),
    ] {
        builder.count(scope, kind, disposition, count)?;
    }
    let record = builder.finish(scope)?;
    scope.record_source_scope(record)
}

fn record_lights(scope: &mut ParseContext<'_, '_>, entities: u64) -> ParseResult<()> {
    let mut builder = scope.source_scope_builder(
        SourceScopeSelectionRequest::DocumentDefault,
        selection_outcome(),
    )?;
    builder.count(
        scope,
        SourceScopeEntityKind::Light,
        SourceScopeDisposition::Selected,
        entities.saturating_sub(1),
    )?;
    builder.count(
        scope,
        SourceScopeEntityKind::Light,
        SourceScopeDisposition::Omitted,
        entities.min(1),
    )?;
    let record = builder.finish(scope)?;
    scope.record_source_scope(record)
}

#[derive(Debug)]
struct TestFormatFailure;

impl fmt::Display for TestFormatFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("failure after source-scope publication")
    }
}

impl std::error::Error for TestFormatFailure {}

impl FormatFailureEvidenceProducer for TestFormatFailure {
    fn code(&self) -> &'static str {
        "test.failure_after_source_scope"
    }

    fn visit_details(&self, _sink: &mut dyn FormatFailureDetailSink) {}
}

#[allow(
    clippy::result_large_err,
    reason = "source-scope assertions inspect complete bounded failure evidence"
)]
fn operation_result<T>(result: ImportResult<T>) -> Result<T, ImportFailure> {
    match result {
        Ok(value) => Ok(value),
        Err(error) => match error.into_operation_failure() {
            Ok(failure) => Err(failure),
            Err(source) => panic!("source-scope test failed before session creation: {source}"),
        },
    }
}

fn request_for(
    exit: Exit,
    entities: u64,
    limits: ResourceLimits,
    loss_policy: LossPolicy,
) -> ImportPlan {
    compile_request(ScopeImporter { exit, entities }, limits, loss_policy)
}

fn compile_request(
    importer: impl Format,
    limits: ResourceLimits,
    loss_policy: LossPolicy,
) -> ImportPlan {
    let mut registry = RegistryBuilder::new();
    registry.register(importer).unwrap();
    let snapshot = registry.freeze(RegistryBuildLimits::default()).unwrap();
    let config = ImportConfigOverlay::default()
        .with_resource_limits(ResourceLimitsOverlay::from_limits(limits))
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

#[allow(
    clippy::result_large_err,
    reason = "source-scope assertions inspect complete bounded failure evidence"
)]
fn run(
    exit: Exit,
    entities: u64,
    limits: ResourceLimits,
    loss_policy: LossPolicy,
) -> Result<ImportReport, ImportFailure> {
    let request = request_for(exit, entities, limits, loss_policy);
    operation_result(request.read_bytes(
        AssetPath::new(SOURCE).unwrap(),
        b"scope",
        ImportOperationControl::default(),
    ))
}

#[allow(
    clippy::result_large_err,
    reason = "source-semantic-loss assertions inspect complete bounded failure evidence"
)]
fn run_source_semantic_loss(loss_policy: LossPolicy) -> Result<ImportReport, ImportFailure> {
    let request = compile_request(
        SourceSemanticLossImporter,
        ResourceLimits::default(),
        loss_policy,
    );
    operation_result(request.read_bytes(
        AssetPath::new(SOURCE).unwrap(),
        b"scope",
        ImportOperationControl::default(),
    ))
}

fn assert_source_semantic_loss(
    evidence: &[baozi_import::ImportLossEvidence],
    disposition: ImportLossDisposition,
) {
    assert_eq!(evidence.len(), 1);
    let evidence = &evidence[0];
    assert_eq!(evidence.kind(), ImportLossKind::SourceSemanticLoss);
    assert_eq!(
        evidence.subject(),
        ImportLossSubject::SourceEntity(SourceScopeEntityKind::AnimationChannel)
    );
    assert_eq!(evidence.code().as_str(), SOURCE_SEMANTIC_LOSS_CODE);
    assert_eq!(evidence.source().as_str(), SOURCE);
    assert_eq!(evidence.raw_range(), None);
    assert_eq!(evidence.disposition(), disposition);
}

fn assert_source_scope_bundle_unpublished(failure: &ImportFailure) {
    assert!(failure.source_scope_record().is_none());
    assert!(failure.loss_evidence().is_empty());
    assert!(failure.diagnostics().is_empty());
    for dimension in [
        ImportDimension::SourceScopeRecordCount,
        ImportDimension::LossEvidenceCount,
        ImportDimension::LossEvidenceBytes,
        ImportDimension::DiagnosticCount,
        ImportDimension::DiagnosticBytes,
    ] {
        assert_eq!(
            failure.ledger().dimension(dimension).unwrap().consumed(),
            0,
            "{dimension:?} must not claim an unpublished bundle"
        );
    }
}

#[test]
fn absent_record_remains_none() {
    let report = run(
        Exit::NoRecord,
        0,
        ResourceLimits::default(),
        LossPolicy::preserve_or_fail(),
    )
    .unwrap();
    assert!(report.source_scope_record().is_none());
}

#[test]
fn source_semantic_loss_requires_explicit_authority_and_retains_typed_evidence() {
    let failure = run_source_semantic_loss(LossPolicy::preserve_or_fail())
        .expect_err("source semantic loss must be rejected by default");

    assert_source_semantic_loss(
        failure.loss_evidence(),
        ImportLossDisposition::RejectedByLossPolicy,
    );
    assert_eq!(failure.diagnostics().len(), 1);
    assert_eq!(
        failure.diagnostics()[0].object_path(),
        Some("/animations/3/channels/5")
    );
    assert!(matches!(
        failure.cause(),
        ImportCause::Scope(abort)
            if abort.owner() == CauseOwner::Import
                && matches!(
                    abort.cause(),
                    ScopeAbortCause::SourceSemanticLossRejectedByLossPolicy { code }
                        if code.as_str() == SOURCE_SEMANTIC_LOSS_CODE
                )
    ));

    let report = run_source_semantic_loss(
        LossPolicy::preserve_or_fail().allow(ImportLossKind::SourceSemanticLoss),
    )
    .expect("explicit source semantic loss authority must allow publication");
    assert_source_semantic_loss(report.loss_evidence(), ImportLossDisposition::Applied);
    assert_eq!(report.diagnostics().len(), 1);
    assert_eq!(
        report.diagnostics()[0].object_path(),
        Some("/animations/3/channels/5")
    );
    assert_eq!(report.ledger().current_live_bytes(), 0);
}

#[test]
fn zero_count_observes_cancellation_before_admission() {
    let cancellation = CancellationToken::new();
    let request = compile_request(
        CancelBeforeCountImporter {
            cancellation: cancellation.clone(),
        },
        ResourceLimits::default(),
        LossPolicy::preserve_or_fail(),
    );
    let failure = operation_result(request.read_bytes(
        AssetPath::new(SOURCE).unwrap(),
        b"scope",
        ImportOperationControl::default().with_cancellation(cancellation),
    ))
    .unwrap_err();
    assert!(matches!(failure.cause(), ImportCause::Scope(abort)
        if matches!(abort.cause(), ScopeAbortCause::Control(ControlCause::Cancelled { origin: CancellationOrigin::Signal }))));
    assert_source_scope_bundle_unpublished(&failure);
    let items = failure
        .ledger()
        .dimension(ImportDimension::SourceScopeItemCount)
        .unwrap();
    assert_eq!(items.attempted(), 0);
    assert_eq!(items.consumed(), 0);
    assert_eq!(failure.ledger().current_live_bytes(), 0);
}

#[test]
fn record_survives_success_with_exact_typed_counts() {
    let report = run(
        Exit::Success,
        2,
        ResourceLimits::default(),
        LossPolicy::preserve_or_fail(),
    )
    .unwrap();
    let record = report.source_scope_record().unwrap();
    assert_eq!(record.counts(SourceScopeEntityKind::Scene).selected(), 1);
    assert_eq!(record.counts(SourceScopeEntityKind::Scene).omitted(), 1);
    assert_eq!(report.ledger().current_live_bytes(), 0);
}

#[test]
fn batched_counts_remain_partitioned_by_source_entity_kind() {
    let report = run(
        Exit::TypedSuccess,
        0,
        ResourceLimits::default(),
        LossPolicy::preserve_or_fail(),
    )
    .unwrap();
    let record = report.source_scope_record().unwrap();
    assert_eq!(record.counts(SourceScopeEntityKind::Scene).selected(), 1);
    assert_eq!(record.counts(SourceScopeEntityKind::Scene).omitted(), 0);
    assert_eq!(record.counts(SourceScopeEntityKind::Node).selected(), 0);
    assert_eq!(record.counts(SourceScopeEntityKind::Node).omitted(), 3);
    assert_eq!(record.counts(SourceScopeEntityKind::Mesh).selected(), 2);
    assert_eq!(record.counts(SourceScopeEntityKind::Material).total(), 0);
}

#[test]
fn light_definition_counts_remain_distinct_from_node_placements() {
    let report = run(
        Exit::LightSuccess,
        3,
        ResourceLimits::default(),
        LossPolicy::preserve_or_fail(),
    )
    .unwrap();
    let record = report.source_scope_record().unwrap();
    assert_eq!(record.counts(SourceScopeEntityKind::Light).selected(), 2);
    assert_eq!(record.counts(SourceScopeEntityKind::Light).omitted(), 1);
    assert_eq!(record.counts(SourceScopeEntityKind::Node).total(), 0);
}

#[test]
fn record_survives_a_later_format_failure() {
    let failure = run(
        Exit::FailureAfterRecord,
        2,
        ResourceLimits::default(),
        LossPolicy::preserve_or_fail(),
    )
    .unwrap_err();
    assert_eq!(
        failure
            .source_scope_record()
            .unwrap()
            .counts(SourceScopeEntityKind::Scene)
            .total(),
        2
    );
    assert_eq!(failure.ledger().current_live_bytes(), 0);
}

#[test]
fn duplicate_record_rejects_and_retains_first_counts() {
    let failure = run(
        Exit::Duplicate,
        1,
        ResourceLimits::default(),
        LossPolicy::preserve_or_fail(),
    )
    .unwrap_err();
    assert_eq!(
        failure
            .source_scope_record()
            .unwrap()
            .counts(SourceScopeEntityKind::Scene)
            .total(),
        1
    );
    assert!(matches!(failure.cause(), ImportCause::Scope(abort)
        if matches!(abort.cause(), ScopeAbortCause::DescriptorContract { code: "source-scope-record-already-submitted" })));
}

#[test]
fn source_cardinality_and_record_limits_preserve_real_admission() {
    let mut limits = ResourceLimits::default();
    limits.max_source_scope_items = 3;
    let report = run(
        Exit::Success,
        3,
        limits.clone(),
        LossPolicy::preserve_or_fail(),
    )
    .unwrap();
    let items = report
        .ledger()
        .dimension(ImportDimension::SourceScopeItemCount)
        .unwrap();
    assert_eq!(items.attempted(), 3);
    assert_eq!(items.consumed(), 3);
    limits.max_source_scope_items = 2;
    let failure = run(
        Exit::Success,
        3,
        limits.clone(),
        LossPolicy::preserve_or_fail(),
    )
    .unwrap_err();
    assert_source_scope_bundle_unpublished(&failure);
    assert_eq!(
        failure
            .ledger()
            .dimension(ImportDimension::SourceScopeItemCount)
            .unwrap()
            .attempted(),
        3
    );
    assert_eq!(
        failure
            .ledger()
            .dimension(ImportDimension::SourceScopeItemCount)
            .unwrap()
            .consumed(),
        1
    );
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    limits.max_source_scope_items = 3;
    limits.max_source_scope_records = 0;
    let failure = run(Exit::Success, 3, limits, LossPolicy::preserve_or_fail()).unwrap_err();
    assert_source_scope_bundle_unpublished(&failure);
    assert_eq!(failure.ledger().current_live_bytes(), 0);
}

#[test]
fn selection_request_and_outcome_survive_success_and_later_failure() {
    for requested in [
        SourceScopeSelectionRequest::DocumentDefault,
        SourceScopeSelectionRequest::ExplicitScene { scene_index: 3 },
    ] {
        for fail_after_record in [false, true] {
            let request = compile_request(
                SelectionImporter {
                    requested,
                    actual_scene: Some(3),
                    document: SOURCE,
                    fail_after_record,
                },
                ResourceLimits::default(),
                LossPolicy::preserve_or_fail(),
            );
            let result = operation_result(request.read_bytes(
                AssetPath::new(SOURCE).unwrap(),
                b"scope",
                ImportOperationControl::default(),
            ));
            let record = match &result {
                Ok(report) => report.source_scope_record().unwrap(),
                Err(failure) => failure.source_scope_record().unwrap(),
            };
            assert_eq!(result.is_err(), fail_after_record);
            assert_eq!(record.selection_request(), &requested);
            assert_eq!(record.selection_outcome().scene_index(), Some(3));
            assert_eq!(record.counts(SourceScopeEntityKind::Scene).selected(), 1);
        }
    }
}

#[test]
fn invalid_selection_request_outcome_pairs_are_rejected_before_evidence_admission() {
    for (requested, actual_scene, document, code) in [
        (
            SourceScopeSelectionRequest::ExplicitScene { scene_index: 3 },
            Some(4),
            SOURCE,
            "source-scope-selection-request-mismatch",
        ),
        (
            SourceScopeSelectionRequest::ExplicitScene { scene_index: 0 },
            None,
            SOURCE,
            "source-scope-selection-request-mismatch",
        ),
        (
            SourceScopeSelectionRequest::DocumentDefault,
            Some(3),
            "other.scope",
            "source-scope-selection-document-mismatch",
        ),
    ] {
        let request = compile_request(
            SelectionImporter {
                requested,
                actual_scene,
                document,
                fail_after_record: false,
            },
            ResourceLimits::default(),
            LossPolicy::preserve_or_fail(),
        );
        let failure = operation_result(request.read_bytes(
            AssetPath::new(SOURCE).unwrap(),
            b"scope",
            ImportOperationControl::default(),
        ))
        .unwrap_err();
        assert!(matches!(
            failure.cause(),
            ImportCause::Scope(abort)
                if matches!(abort.cause(), ScopeAbortCause::DescriptorContract {code: actual} if *actual == code)
        ));
        assert_source_scope_bundle_unpublished(&failure);
        assert_eq!(failure.ledger().current_live_bytes(), 0);
    }
}
