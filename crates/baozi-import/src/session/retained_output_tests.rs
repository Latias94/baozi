use super::*;
use crate::authoring::{
    AuthoredTransform, NodeAuthoringNode, NodeLocalId, Presence, SceneAuthoringBatch,
};
use crate::{
    CapabilityStatus, CompiledOptions, DependencyRequirement, DependencyRoleId, DetectionOutcome,
    DetectionResult, DetectionScope, DiagnosticCode, DiagnosticSeverity, Format, FormatCapability,
    FormatDescriptor, FormatEncoding, ImportConfigOverlay, ImportLossDisposition, ImportLossKind,
    ImportLossSubject, ImportRequest, ImportRequestLayer, LossPolicy, NoFormatOptions,
    OptionCompileError, OptionCompileLimits, Probe, ReadConfidence, RegistryBuildLimits,
    RegistryBuildScope, RegistryBuilder, SourceScopeDisposition, SourceScopeEntityKind,
    SourceScopeSelectionOutcome, SourceScopeSelectionRequest,
};
use baozi_io::AuthorityDomain;
use baozi_operation::{CancellationOrigin, CancellationToken, ProgressDecision};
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
            closure.count(
                exec,
                SourceScopeEntityKind::Node,
                SourceScopeDisposition::Selected,
                1,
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
        context.submit(SceneAuthoringBatch::from_nodes(
            Presence::Present(&roots),
            &nodes,
        ))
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

fn retained_source() -> AssetPath {
    AssetPath::new(format!(
        "models/{}scene.retained",
        "long-directory/".repeat(24),
    ))
    .unwrap()
}

fn start_store(request: &ImportPlan) -> ImportStoreSessionOwner {
    let plan = try_import_store_plan(request.limits()).unwrap();
    ImportStoreSessionOwner::try_new(ImportOperationControl::default(), plan).unwrap()
}

#[test]
fn completed_evidence_vector_keeps_its_original_backing_and_payload() {
    struct DropValue<'value> {
        drops: &'value AtomicUsize,
        value: u64,
    }

    impl Drop for DropValue<'_> {
        fn drop(&mut self) {
            self.drops.fetch_add(1, Ordering::SeqCst);
        }
    }

    let request = request(false);
    let mut store = start_store(&request);
    let baseline = store
        .with_root_execution(|exec| exec.dimension_state(ImportDimension::ScratchBytes))
        .unwrap()
        .live_bytes();
    let drops = AtomicUsize::new(0);
    let mut values = AccountedVec::new();
    values
        .try_reserve(1, "completed-evidence-vector", |bytes| {
            store
                .with_root_execution(|exec| {
                    exec.reserve_retained(ImportDimension::ScratchBytes, bytes)
                })
                .map_err(|cause| cause.into_scope_abort_cause())
        })
        .unwrap();
    values
        .try_push_reserved(DropValue {
            drops: &drops,
            value: 37,
        })
        .unwrap_or_else(|_| panic!("the evidence slot was admitted"));
    let backing = values.as_ptr();
    let capacity = values.capacity();
    assert_eq!(
        store
            .with_root_execution(|exec| exec.dimension_state(ImportDimension::ScratchBytes))
            .unwrap()
            .live_bytes(),
        baseline + values.capacity_bytes()
    );
    let terminal = finish_scene(store.into_finish(ImportParserOutcome::Rejected)).unwrap();
    assert!(matches!(
        terminal,
        ImportStoreTerminalOutcome::Failure { .. }
    ));
    assert_eq!(drops.load(Ordering::SeqCst), 0);

    let values = values.into_vec();
    assert_eq!(values.as_ptr(), backing);
    assert_eq!(values.capacity(), capacity);
    assert_eq!(values[0].value, 37);
    assert_eq!(drops.load(Ordering::SeqCst), 0);
    drop(values);
    assert_eq!(drops.load(Ordering::SeqCst), 1);
}

#[test]
fn successful_observations_and_evidence_survive_scene_drop() {
    let observer = Arc::new(());
    let observer_lifetime = Arc::downgrade(&observer);
    let control = ImportOperationControl::default().with_progress_observer(
        move |_: baozi_operation::ProgressEvent<ImportProgressPhase, ImportProgressUnit>| {
            let _observer = &observer;
            ProgressDecision::Continue
        },
    );
    let result = request(false).read_bytes(retained_source(), b"immutable-input", control);
    let report = result.unwrap();
    assert!(observer_lifetime.upgrade().is_none());
    assert!(!report.optional_dependency_evidence().is_empty());
    assert!(!report.loss_evidence().is_empty());
    assert!(!report.diagnostics().is_empty());
    let loss_diagnostic = report
        .diagnostics()
        .iter()
        .find(|diagnostic| diagnostic.code().as_str() == "test.omitted_image")
        .expect("the actual source-semantic loss must retain its diagnostic");
    assert_eq!(loss_diagnostic.object_path(), Some("/images/0"));
    assert_eq!(
        report
            .source_scope_record()
            .unwrap()
            .counts(SourceScopeEntityKind::Node)
            .selected(),
        1,
    );
    let (scene, evidence) = report.into_parts();
    let source = evidence.source().as_str();
    assert!(source.len() > 300);
    assert!(
        evidence
            .resources()
            .acquired()
            .any(|node| node.identity().value().as_str() == source)
    );
    drop(scene);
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
        evidence
            .resources()
            .primary()
            .identity()
            .value()
            .as_str()
            .len()
            > 300
    );
    drop(evidence);
}

#[test]
fn required_dependency_context_and_other_failure_evidence_survive_until_host_unwind() {
    let result = request(true).read_bytes(
        retained_source(),
        b"immutable-input",
        ImportOperationControl::default(),
    );
    let failure = result.unwrap_err().into_operation_failure().unwrap();
    let context = failure.cause().dependency_context().unwrap();
    assert_eq!(context.role().as_str(), "retained.payload");
    assert!(context.origin().path().as_str().len() > 300);
    assert!(!failure.diagnostics().is_empty());
    assert!(failure.source_scope_record().is_some());
    let unwind = catch_unwind(AssertUnwindSafe(move || {
        let _failure = failure;
        panic!("ordinary host unwind while retaining failed import evidence");
    }));
    assert!(unwind.is_err());
    drop(unwind);
}

#[test]
fn evidence_drop_before_scene_preserves_the_published_generation() {
    let result = request(false).read_bytes(
        retained_source(),
        b"immutable-input",
        ImportOperationControl::default(),
    );
    let (scene, evidence) = result.unwrap().into_parts();
    drop(evidence);
    assert_eq!(scene.node_count(), 1);
    assert!(scene.nodes().next().is_some());
    drop(scene);
}

#[test]
fn replacing_an_accounted_error_releases_its_detail_before_terminal_publication() {
    let request = request(true);
    let finish = {
        let mut store = start_store(&request);
        let scratch_baseline = store
            .with_root_execution(|exec| exec.dimension_state(ImportDimension::ScratchBytes))
            .unwrap()
            .live_bytes();
        let path = AssetPath::new("models/retained.asset").unwrap();
        let (context, storage) = store
            .with_root_execution(|exec| {
                crate::DependencyFailureContext::try_capture(
                    exec,
                    Some(&AuthorityDomain::new()),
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
        assert!(
            store
                .with_root_execution(|exec| exec.dimension_state(ImportDimension::ScratchBytes))
                .unwrap()
                .live_bytes()
                > scratch_baseline
        );
        assert!(error.cause().dependency_context().is_some());
        error.replace_cause(ImportCause::UnsupportedFormat);
        assert!(matches!(error.cause(), ImportCause::UnsupportedFormat));
        assert_eq!(
            store
                .with_root_execution(|exec| exec.dimension_state(ImportDimension::ScratchBytes))
                .unwrap()
                .live_bytes(),
            scratch_baseline
        );
        drop(error);
        store.into_finish(ImportParserOutcome::Rejected)
    };
    let terminal = finish_scene(finish).unwrap();
    assert!(matches!(
        terminal,
        ImportStoreTerminalOutcome::Failure { .. }
    ));
}

#[test]
fn ambiguous_candidate_handle_retains_its_actual_storage_after_terminal_drop() {
    let request = request(false);
    let (finish, candidates) = {
        let mut store = start_store(&request);
        let mut identities = AccountedVec::new();
        identities
            .try_reserve(2, "test-ambiguous-identities", |bytes| {
                store.with_root_execution(|exec| {
                    reserve_retained_bytes(exec, ImportDimension::ScratchBytes, bytes)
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
        (store.into_finish(ImportParserOutcome::Rejected), candidates)
    };
    drop(finish_scene(finish).unwrap());
    assert_eq!(candidates[0].as_str(), "dev.baozi.test.first");
    assert_eq!(candidates[1].as_str(), "dev.baozi.test.second");
    drop(candidates);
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
fn format_failure_retained_by_an_extension_keeps_its_storage_after_session_drop() {
    let escaped = Arc::new(Mutex::new(None));
    let request = request_for(EscapingFailureImporter {
        escaped: Arc::clone(&escaped),
    });
    let result = request.read_bytes(
        retained_source(),
        b"immutable-input",
        ImportOperationControl::default(),
    );
    let failure = result.unwrap_err().into_operation_failure().unwrap();
    assert!(matches!(failure.cause(), ImportCause::Scope(_)));
    drop(failure);
    let escaped = escaped.lock().unwrap().take().unwrap();
    let ParseFailureKind::Format(envelope) = escaped.into_kind() else {
        panic!("the escaped transport must retain its original format evidence");
    };
    assert_eq!(envelope.code(), "test.retained_format_failure");
    assert_eq!(envelope.details().len(), 1);
    assert!(envelope.has_storage());
    drop(envelope);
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
        context.submit(SceneAuthoringBatch::from_nodes(
            Presence::Present(&roots),
            &nodes,
        ))?;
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
        let result = request_for(completion).read_bytes(
            retained_source(),
            b"immutable-input",
            ImportOperationControl::default(),
        );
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
        drop(failure);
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
        let result = request_for(ParserCompletion::FailureAfterSubmission).read_bytes(
            retained_source(),
            b"immutable-input",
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
                    failure.resource_usage().terminal_cause(),
                    ImportTerminalCause::Failure(terminal)
                        if terminal.class() == crate::ImportTerminalFailureClass::Control
                ));
            }
        }
        assert!(failure.resource_usage().peak_live_bytes() > 0, "{mode:?}");
        drop(failure);
    }
}
