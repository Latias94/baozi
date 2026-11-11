use super::*;
use crate::authoring::{
    AuthoredTransform, NodeAuthoringNode, NodeLocalId, Presence, StaticSceneBuilder,
};
use crate::{
    CapabilityStatus, CompiledOptions, DependencyRequirement, DependencyRoleId, DetectionOutcome,
    DetectionResult, DiagnosticCode, DiagnosticSeverity, Format, FormatCapability,
    FormatDescriptor, FormatEncoding, ImportConfigOverlay, ImportLossDisposition, ImportLossKind,
    ImportLossSubject, ImportRequest, ImportRequestLayer, LossPolicy, NoFormatOptions,
    OptionCompileError, OptionCompileLimits, ReadConfidence, RegistryBuildLimits,
    RegistryBuildScope, RegistryBuilder, SourceScopeDisposition, SourceScopeEntityKind,
    SourceScopeSelectionOutcome, SourceScopeSelectionRequest,
};
use baozi_operation::{
    CancellationOrigin, CancellationToken, PhysicalStorageAccountFactory,
    PhysicalStorageAccountFactoryLimits, PhysicalStorageAccountLimits, ProgressDecision,
};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

struct RetainedOutputImporter {
    required: bool,
}

impl Format for RetainedOutputImporter {
    type Options = NoFormatOptions;

    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor::builder(
            FormatId::new("dev.baozi.test.retained-output").unwrap(),
            "Retained output lifetime",
        )
        .extensions(["retained"])
        .encoding(FormatEncoding::Binary)
        .capabilities([(FormatCapability::Geometry, CapabilityStatus::Supported)])
        .dependency_roles([(
            role(),
            if self.required {
                DependencyRequirement::Required
            } else {
                DependencyRequirement::Optional
            },
        )])
        .build()
        .unwrap()
    }

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn detect(
        &self,
        _probe: &Probe<'_>,
        _hint: &ReadHint,
        _scope: &mut DetectionScope<'_, '_>,
    ) -> DetectionResult<DetectionOutcome> {
        Ok(DetectionOutcome::Match(ReadConfidence::Certain))
    }

    fn parse(
        &self,
        _options: &Self::Options,
        context: &mut ParseContext<'_, '_>,
    ) -> crate::ParseResult<()> {
        (|| -> crate::ParseResult<()> {
            let exec = &mut *context;
            exec.emit_diagnostic(
                DiagnosticSeverity::Warning,
                DiagnosticCode::new("test.retained_output").unwrap(),
                format_args!("this retained diagnostic keeps its source and message"),
            )?;
            let source = exec.source().clone();
            let mut closure = exec.source_scope_builder(
                SourceScopeSelectionRequest::DocumentDefault,
                SourceScopeSelectionOutcome::parentless_node_projection(source),
            )?;
            closure.observe(
                exec,
                SourceScopeEntityKind::Node,
                SourceScopeDisposition::Selected,
                "nodes/zero",
            )?;
            let finalized = closure.finish(exec)?;
            exec.record_source_scope(finalized)?;
            let reference = "textures/retained-and-unavailable-image.bin";
            let origin = exec.root_origin();
            let dependency = exec.dependency(&origin, &role(), reference)?;
            if dependency.unavailable_evidence().is_some() {
                exec.record_source_semantic_loss(
                    DiagnosticCode::new("test.omitted_image").unwrap(),
                    SourceScopeEntityKind::Image,
                    "/images/0",
                    |_| {},
                    format_args!("omitted the image whose optional dependency is unavailable"),
                )?;
            }
            Ok(())
        })()?;
        let roots = [NodeLocalId::new(0)];
        let nodes = [NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Absent,
            Presence::Absent,
        )];
        context.submit(StaticSceneBuilder::new(Presence::Present(&roots), &nodes))
    }
}

fn role() -> DependencyRoleId {
    DependencyRoleId::new("retained.payload").unwrap()
}

fn request(required: bool) -> ImportPlan {
    request_for(RetainedOutputImporter { required })
}

fn request_for(importer: impl Format + 'static) -> ImportPlan {
    let mut registry = RegistryBuilder::new();
    registry.register(importer).unwrap();
    registry
        .freeze(RegistryBuildLimits::default())
        .unwrap()
        .plan(
            &ImportRequest::from_layers(
                ImportRequestLayer::default(),
                ImportRequestLayer::new(
                    ImportConfigOverlay::default().with_loss_policy(
                        LossPolicy::preserve_or_fail()
                            .allow(ImportLossKind::OptionalDependencyUnavailable)
                            .allow(ImportLossKind::SourceSemanticLoss),
                    ),
                ),
            ),
            OptionCompileLimits::default(),
        )
        .unwrap()
}

fn run(
    request: &ImportPlan,
) -> (
    crate::ImportResult<ImportReport>,
    PhysicalStorageAccountFactory,
) {
    run_with_control(request, ImportOperationControl::default())
}

fn run_with_control(
    request: &ImportPlan,
    control: ImportOperationControl,
) -> (
    crate::ImportResult<ImportReport>,
    PhysicalStorageAccountFactory,
) {
    let authority = DirectBytesAuthority::new();
    let source = AssetPath::new(format!(
        "models/{}scene.retained",
        "long-directory/".repeat(24),
    ))
    .unwrap();
    let mut data = ImportSessionData::new(request, source);
    let (store, factory) = start_store_with_control(request, control);
    let finish = {
        let mut session = ImportSession::new(
            request,
            &authority,
            ResolverBinding::custom(&DenyDependencies),
            &mut data,
            store,
        );
        let execution = session.execute_bytes(b"immutable-input", SessionCreatedProof::new());
        let (store, outcome) = session.stage(execution);
        store.into_finish(outcome)
    };
    (data.finish(finish), factory)
}

fn start_store(request: &ImportPlan) -> (ImportStoreSessionOwner, PhysicalStorageAccountFactory) {
    start_store_with_control(request, ImportOperationControl::default())
}

fn start_store_with_control(
    request: &ImportPlan,
    control: ImportOperationControl,
) -> (ImportStoreSessionOwner, PhysicalStorageAccountFactory) {
    let factory = PhysicalStorageAccountFactory::try_new(
        PhysicalStorageAccountFactoryLimits::new(u64::MAX, 1).unwrap(),
    )
    .unwrap();
    let physical_account = factory
        .try_create_account(PhysicalStorageAccountLimits::new(u64::MAX, u64::MAX).unwrap())
        .unwrap();

    let plan = try_import_store_plan(request.limits()).unwrap();
    let store = ImportStoreSessionOwner::try_new(control, physical_account, plan).unwrap();
    (store, factory)
}

#[test]
fn successful_manifest_and_evidence_keep_their_physical_storage_after_scene_drop() {
    let (result, factory) = run(&request(false));
    let report = result.unwrap();
    assert!(!report.optional_dependency_evidence().is_empty());
    assert!(!report.loss_evidence().is_empty());
    assert!(!report.diagnostics().is_empty());
    let loss_diagnostic = report
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.code().as_str() == "test.omitted_image")
        .expect("the actual source-semantic loss must retain its diagnostic");
    assert_eq!(loss_diagnostic.object_path(), Some("/images/0"));
    assert_eq!(report.source_scope_record().unwrap().details().len(), 1);
    let (scene, evidence) = report.into_parts();
    assert_eq!(evidence.ledger().current_live_bytes(), 0);
    assert_eq!(evidence.ledger().active_reservations(), 0);
    let source = evidence.source().as_str();
    assert!(source.len() > 300);
    assert!(
        evidence
            .successful_input_manifest()
            .node_classes()
            .iter()
            .any(|node| node.identity().value().as_str() == source)
    );
    assert_eq!(factory.snapshot().live_accounts(), 1);
    drop(scene);
    assert_eq!(factory.snapshot().live_accounts(), 1);
    let loss = evidence
        .loss_evidence()
        .first()
        .expect("the omitted image must retain its actual source-semantic loss");
    assert_eq!(loss.kind(), ImportLossKind::SourceSemanticLoss);
    assert_eq!(
        loss.subject(),
        ImportLossSubject::SourceEntity(SourceScopeEntityKind::Image)
    );
    assert_eq!(loss.code().as_str(), "test.omitted_image");
    assert_eq!(loss.disposition(), ImportLossDisposition::Applied);
    assert_eq!(loss.source(), evidence.source());
    assert!(
        evidence.successful_input_manifest().node_classes()[0]
            .identity()
            .value()
            .as_str()
            .len()
            > 300
    );
    drop(evidence);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn required_dependency_context_and_other_failure_evidence_release_on_host_unwind() {
    let (result, factory) = run(&request(true));
    let failure = result.unwrap_err().into_operation_failure().unwrap();
    let context = failure.cause().dependency_context().unwrap();
    assert_eq!(context.role().as_str(), "retained.payload");
    assert!(context.origin().path().as_str().len() > 300);
    assert!(!failure.diagnostics().is_empty());
    assert!(failure.source_scope_record().is_some());
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    assert_eq!(factory.snapshot().live_accounts(), 1);
    let unwind = catch_unwind(AssertUnwindSafe(move || {
        let _failure = failure;
        panic!("ordinary host unwind while retaining failed import evidence");
    }));
    assert!(unwind.is_err());
    drop(unwind);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn evidence_drop_before_scene_preserves_the_published_generation() {
    let (result, factory) = run(&request(false));
    let (scene, evidence) = result.unwrap().into_parts();
    assert_eq!(factory.snapshot().live_accounts(), 1);
    drop(evidence);
    assert_eq!(factory.snapshot().live_accounts(), 1);
    assert_eq!(scene.node_count(), 1);
    assert!(scene.nodes().next().is_some());
    drop(scene);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn replacing_an_accounted_error_releases_its_detail_before_terminal_publication() {
    let request = request(true);
    let (finish, factory) = {
        let (mut store, started_account) = start_store(&request);
        let baseline = store.account().snapshot();
        let scratch_baseline = store
            .with_root_execution(|exec| exec.dimension_state(ImportDimension::ScratchBytes))
            .unwrap()
            .live_bytes();
        let path = AssetPath::new("models/retained.asset").unwrap();
        let (context, storage) = store
            .with_root_execution(|exec| {
                crate::DependencyFailureContext::try_capture(
                    exec,
                    &AuthorityDomain::new(),
                    &path,
                    &role(),
                    "missing.bin",
                    None,
                    None,
                )
            })
            .unwrap();
        let mut error = AccountedErrorContext::new(
            ImportCause::Scope(ScopeAbort::with_dependency_context(
                ScopeAbortCause::DescriptorContract {
                    code: "test-original-error",
                },
                context,
            )),
            Some(storage),
        );
        assert!(store.account().snapshot().live_retained_bytes() > baseline.live_retained_bytes());
        assert!(error.cause().dependency_context().is_some());
        error.replace_cause(ImportCause::UnsupportedFormat);
        assert!(matches!(error.cause(), ImportCause::UnsupportedFormat));
        assert_eq!(
            store.account().snapshot().live_retained_bytes(),
            baseline.live_retained_bytes()
        );
        assert_eq!(
            store.account().snapshot().live_retained_allocations(),
            baseline.live_retained_allocations()
        );
        assert_eq!(
            store
                .with_root_execution(|exec| exec.dimension_state(ImportDimension::ScratchBytes))
                .unwrap()
                .live_bytes(),
            scratch_baseline
        );
        drop(error);
        (
            store.into_finish(ImportParserOutcome::Rejected),
            started_account,
        )
    };
    let terminal = finish_scene(finish).unwrap();
    let evidence = match &terminal {
        ImportStoreTerminalOutcome::Success { evidence, .. }
        | ImportStoreTerminalOutcome::Failure { evidence, .. } => evidence,
    };
    assert_eq!(evidence.current_live_bytes(), 0);
    drop(terminal);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[test]
fn ambiguous_candidate_handle_retains_its_actual_storage_after_terminal_drop() {
    let request = request(false);
    let (finish, factory, candidates) = {
        let (mut store, started_account) = start_store(&request);
        let mut identities = AccountedVec::new();
        identities
            .try_reserve(2, "test-ambiguous-identities", |bytes| {
                store.with_root_execution(|exec| {
                    reserve_retained_bytes(
                        exec,
                        ImportLedgerPhase::Detection,
                        ImportDimension::ScratchBytes,
                        bytes,
                    )
                })
            })
            .unwrap();
        identities
            .try_push_reserved(FormatId::new("dev.baozi.test.first").unwrap())
            .unwrap();
        identities
            .try_push_reserved(FormatId::new("dev.baozi.test.second").unwrap())
            .unwrap();
        let identity_pointer = identities.as_ptr();
        let candidates = store
            .with_root_execution(|exec| {
                crate::error::DetectionCandidates::try_new(identities, exec)
            })
            .unwrap();
        assert_eq!(candidates.as_slice().as_ptr(), identity_pointer);
        (
            store.into_finish(ImportParserOutcome::Rejected),
            started_account,
            candidates,
        )
    };
    drop(finish_scene(finish).unwrap());
    assert_eq!(factory.snapshot().live_accounts(), 1);
    assert_eq!(candidates[0].as_str(), "dev.baozi.test.first");
    assert_eq!(candidates[1].as_str(), "dev.baozi.test.second");
    drop(candidates);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

struct RetainedFormatFailure;

impl crate::FormatFailureEvidenceProducer for RetainedFormatFailure {
    fn code(&self) -> &str {
        "test.retained_format_failure"
    }

    fn visit_details(&self, sink: &mut dyn crate::FormatFailureDetailSink) {
        sink.string("message", "retained beyond the import session");
    }
}

struct EscapingFailureImporter {
    escaped: Arc<Mutex<Option<crate::ParseFailure>>>,
}

impl Format for EscapingFailureImporter {
    type Options = NoFormatOptions;

    fn descriptor(&self) -> FormatDescriptor {
        RetainedOutputImporter { required: false }.descriptor()
    }

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn detect(
        &self,
        _probe: &Probe<'_>,
        _hint: &ReadHint,
        _scope: &mut DetectionScope<'_, '_>,
    ) -> DetectionResult<DetectionOutcome> {
        Ok(DetectionOutcome::Match(ReadConfidence::Certain))
    }

    fn parse(
        &self,
        _options: &Self::Options,
        context: &mut ParseContext<'_, '_>,
    ) -> crate::ParseResult<()> {
        let failure = context.format_failure(RetainedFormatFailure);
        *self.escaped.lock().unwrap() = Some(failure);
        Err(context.allocation_failure("test-escaping-format-failure"))
    }
}

#[test]
fn format_failure_retained_by_an_extension_keeps_its_lease_after_session_drop() {
    let escaped = Arc::new(Mutex::new(None));
    let request = request_for(EscapingFailureImporter {
        escaped: Arc::clone(&escaped),
    });
    let (result, factory) = run(&request);
    let failure = result.unwrap_err().into_operation_failure().unwrap();
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    assert!(matches!(failure.cause(), ImportCause::Scope(_)));
    drop(failure);
    assert_eq!(factory.snapshot().live_accounts(), 1);
    let escaped = escaped.lock().unwrap().take().unwrap();
    let ParseFailureKind::Format(envelope) = escaped.into_kind() else {
        panic!("the escaped transport must retain its original format evidence");
    };
    assert_eq!(envelope.code(), "test.retained_format_failure");
    assert_eq!(envelope.details().len(), 1);
    assert!(envelope.has_storage());
    drop(envelope);
    assert_eq!(factory.snapshot().live_accounts(), 0);
}

#[derive(Clone, Copy)]
enum ParserCompletion {
    WithoutSubmission,
    FailureAfterSubmission,
    PanicAfterSubmission,
    SwallowedFailure,
}

impl Format for ParserCompletion {
    type Options = NoFormatOptions;

    fn descriptor(&self) -> FormatDescriptor {
        RetainedOutputImporter { required: false }.descriptor()
    }

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn detect(
        &self,
        _probe: &Probe<'_>,
        _hint: &ReadHint,
        _scope: &mut DetectionScope<'_, '_>,
    ) -> DetectionResult<DetectionOutcome> {
        Ok(DetectionOutcome::Match(ReadConfidence::Certain))
    }

    fn parse(
        &self,
        _options: &Self::Options,
        context: &mut ParseContext<'_, '_>,
    ) -> crate::ParseResult<()> {
        if matches!(self, Self::WithoutSubmission) {
            return Ok(());
        }
        let failure = if matches!(self, Self::FailureAfterSubmission | Self::SwallowedFailure) {
            Some(context.format_failure(RetainedFormatFailure))
        } else {
            None
        };
        let roots = [NodeLocalId::new(0)];
        let nodes = [NodeAuthoringNode::new(
            Presence::Absent,
            AuthoredTransform::identity_trs(),
            Presence::Absent,
            Presence::Absent,
        )];
        context.submit(StaticSceneBuilder::new(Presence::Present(&roots), &nodes))?;
        match self {
            Self::FailureAfterSubmission => Err(failure.unwrap()),
            Self::PanicAfterSubmission => panic!("parser panic after a validated candidate"),
            Self::SwallowedFailure => {
                drop(failure);
                Ok(())
            }
            Self::WithoutSubmission => unreachable!("the missing-submission path returned above"),
        }
    }
}

#[test]
fn parser_acceptance_requires_submission_and_preserves_rejection_after_a_candidate() {
    for completion in [
        ParserCompletion::WithoutSubmission,
        ParserCompletion::FailureAfterSubmission,
        ParserCompletion::PanicAfterSubmission,
        ParserCompletion::SwallowedFailure,
    ] {
        let (result, factory) = run(&request_for(completion));
        let failure = result.unwrap_err().into_operation_failure().unwrap();
        match completion {
            ParserCompletion::WithoutSubmission => {
                assert_eq!(
                    failure.last_completed().phase(),
                    ImportPhase::SelectionCompleted
                );
                assert!(matches!(failure.cause(), ImportCause::Scope(abort)
                if matches!(abort.cause(), ScopeAbortCause::DescriptorContract {
                    code: "parse-success-without-validated-scene",
                })));
            }
            ParserCompletion::FailureAfterSubmission => {
                assert_eq!(failure.last_completed().phase(), ImportPhase::Validated);
                assert!(matches!(failure.cause(), ImportCause::Format(envelope)
                    if envelope.code() == "test.retained_format_failure" && envelope.has_storage()));
            }
            ParserCompletion::PanicAfterSubmission => {
                assert_eq!(failure.last_completed().phase(), ImportPhase::Validated);
                assert!(matches!(
                    failure.cause(),
                    ImportCause::TrustedExtension {
                        boundary: TrustedExtensionBoundary::Importer,
                        code: "importer-panicked",
                    }
                ));
            }
            ParserCompletion::SwallowedFailure => {
                assert_eq!(failure.last_completed().phase(), ImportPhase::Validated);
                assert!(matches!(failure.cause(), ImportCause::Scope(abort)
                if matches!(abort.cause(), ScopeAbortCause::DescriptorContract {
                    code: "format-failure-was-swallowed",
                })));
            }
        }
        assert_eq!(failure.ledger().current_live_bytes(), 0);
        assert_eq!(failure.ledger().active_reservations(), 0);
        drop(failure);
        assert_eq!(factory.snapshot().live_accounts(), 0);
    }
}

#[test]
fn candidate_format_failure_yields_to_freeze_first_control() {
    #[derive(Clone, Copy, Debug)]
    enum FinalControl {
        None,
        Observer,
        Signal,
    }

    for mode in [
        FinalControl::None,
        FinalControl::Observer,
        FinalControl::Signal,
    ] {
        let cancellation = CancellationToken::new();
        let cancellation_from_observer = cancellation.clone();
        let final_events = Arc::new(AtomicUsize::new(0));
        let observed_final_events = Arc::clone(&final_events);
        let control = ImportOperationControl::default()
            .with_cancellation(cancellation)
            .with_progress_observer(
                move |event: baozi_operation::ProgressEvent<
                    ImportProgressPhase,
                    ImportProgressUnit,
                >| {
                    if event.phase() == ImportProgressPhase::Finalize {
                        observed_final_events.fetch_add(1, Ordering::AcqRel);
                        match mode {
                            FinalControl::None => {}
                            FinalControl::Observer => return ProgressDecision::Cancel,
                            FinalControl::Signal => cancellation_from_observer.cancel(),
                        }
                    }
                    ProgressDecision::Continue
                },
            );
        let (result, factory) = run_with_control(
            &request_for(ParserCompletion::FailureAfterSubmission),
            control,
        );
        let failure = result.unwrap_err().into_operation_failure().unwrap();

        assert_eq!(final_events.load(Ordering::Acquire), 1, "{mode:?}");
        assert_eq!(failure.last_completed().phase(), ImportPhase::Validated);
        assert!(failure.scene_validation_error().is_none());
        assert!(failure.terminal_control_cause().is_none());
        match mode {
            FinalControl::None => {
                let ImportCause::Format(envelope) = failure.cause() else {
                    panic!("a ready rejected candidate must keep its original format failure");
                };
                assert_eq!(envelope.code(), "test.retained_format_failure");
                assert!(envelope.has_storage());
                assert!(matches!(
                    failure.cause().owner(),
                    crate::CauseOwner::Format(_)
                ));
            }
            FinalControl::Observer | FinalControl::Signal => {
                let ImportCause::Scope(abort) = failure.cause() else {
                    panic!("freeze-first control must override the returned format failure");
                };
                let expected = match mode {
                    FinalControl::Observer => CancellationOrigin::Observer,
                    FinalControl::Signal => CancellationOrigin::Signal,
                    FinalControl::None => unreachable!(),
                };
                assert!(matches!(
                    abort.cause(),
                    ScopeAbortCause::Control(ControlCause::Cancelled { origin })
                        if *origin == expected
                ));
                assert_eq!(failure.cause().owner(), crate::CauseOwner::Operation);
                assert!(matches!(
                    failure.ledger().terminal_cause(),
                    ImportTerminalCause::Failure(terminal)
                        if terminal.class() == crate::ImportTerminalFailureClass::Control
                ));
            }
        }
        let output = failure
            .ledger()
            .dimension(ImportDimension::CanonicalOutputBytes)
            .unwrap();
        assert_eq!(output.committed(), 0);
        assert_eq!(failure.ledger().committed_scene_publications(), 0);
        assert_eq!(failure.ledger().current_live_bytes(), 0);
        assert_eq!(failure.ledger().active_reservations(), 0);
        drop(failure);
        assert_eq!(factory.snapshot().live_accounts(), 0, "{mode:?}");
    }
}
