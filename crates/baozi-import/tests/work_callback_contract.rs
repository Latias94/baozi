mod support;

use baozi_core::FormatId;
use baozi_import::{
    CauseOwner, CompiledOptions, DetectionFailure, DetectionFaultCode, DetectionOutcome,
    DetectionResult, DetectionScope, Format, FormatDescriptor, FormatEncoding,
    FormatFailureDetailSink, FormatFailureDetailValue, FormatFailureEvidenceProducer, ImportCause,
    ImportConfigOverlay, ImportDimension, ImportFailure, ImportOperationControl, ImportPhase,
    ImportPlan, ImportProgressPhase, ImportProgressUnit, ImportReport, ImportRequest,
    ImportRequestLayer, ImportResult, ImportWorkClass, NoFormatOptions, OptionCompileError,
    OptionCompileLimits, ParseContext, ParseResult, ReadConfidence, ReadHint, RegistryBuildLimits,
    RegistryBuildScope, RegistryBuilder, ResourceLimits, ResourceLimitsOverlay, ScopeAbortCause,
    TrustedExtensionBoundary,
};
use baozi_io::AssetPath;
use baozi_operation::{
    CancellationOrigin, CancellationToken, ControlCause, ProgressDecision, ProgressEvent,
};
use std::rc::Rc;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Case {
    Batches,
    Zero,
    AtomicDenial,
    ItemDenial,
    CancelBetweenBatches,
    CancelAfterSubmit,
    Progress,
    ObserverCancel,
    ObserverPanic,
    SemanticError,
    SyntaxError,
    FormatError,
    CodePanic,
    DetailsPanic,
    DropPanic,
    CodeAndDropPanic,
    FormatCancel,
    Panic,
    PanicCancel,
    SubmitError,
    SubmitPanic,
}

#[derive(Default)]
struct Observation {
    entries: AtomicUsize,
    writes: AtomicUsize,
    owned_drops: AtomicUsize,
    producer_drops: AtomicUsize,
    code: AtomicUsize,
    details: AtomicUsize,
    submitted: AtomicUsize,
    progress: Mutex<Vec<u64>>,
}

struct OwnedValue(Arc<Observation>);
impl Drop for OwnedValue {
    fn drop(&mut self) {
        self.0.owned_drops.fetch_add(1, Ordering::SeqCst);
    }
}

struct Producer {
    case: Case,
    observation: Arc<Observation>,
    token: CancellationToken,
    // A format's local error producer need not be Send; only its captured evidence is retained.
    marker: Rc<()>,
}
impl FormatFailureEvidenceProducer for Producer {
    fn code(&self) -> &str {
        self.observation.code.fetch_add(1, Ordering::SeqCst);
        if matches!(self.case, Case::CodePanic | Case::CodeAndDropPanic) {
            panic!("format code callback");
        }
        "test.direct_format"
    }

    fn visit_details(&self, sink: &mut dyn FormatFailureDetailSink) {
        self.observation.details.fetch_add(1, Ordering::SeqCst);
        assert_eq!(Rc::strong_count(&self.marker), 1);
        sink.unsigned("line", 7);
        sink.unsigned("column", 11);
        if self.case == Case::DetailsPanic {
            panic!("format details callback");
        }
        if self.case == Case::FormatCancel {
            self.token.cancel();
        }
    }
}
impl Drop for Producer {
    fn drop(&mut self) {
        self.observation
            .producer_drops
            .fetch_add(1, Ordering::SeqCst);
        if matches!(self.case, Case::DropPanic | Case::CodeAndDropPanic) {
            panic!("format producer destructor");
        }
    }
}

struct WorkImporter {
    case: Case,
    observation: Arc<Observation>,
    token: CancellationToken,
}
impl Format for WorkImporter {
    type Options = NoFormatOptions;

    fn compile_defaults(
        &self,
        scope: &mut RegistryBuildScope<'_>,
    ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
        NoFormatOptions::compile_defaults(scope)
    }

    fn descriptor(&self) -> FormatDescriptor {
        FormatDescriptor::builder(
            FormatId::new("dev.baozi.test.direct-work").unwrap(),
            "Direct work contract",
        )
        .extensions(["direct-work"])
        .encoding(FormatEncoding::Binary)
        .build()
        .unwrap()
    }

    fn detect(
        &self,
        _: &baozi_import::Probe<'_>,
        _: &ReadHint,
        _: &mut DetectionScope<'_, '_>,
    ) -> DetectionResult<DetectionOutcome> {
        Ok(DetectionOutcome::Match(ReadConfidence::Certain))
    }

    fn parse(&self, _: &Self::Options, context: &mut ParseContext<'_, '_>) -> ParseResult<()> {
        self.observation.entries.fetch_add(1, Ordering::SeqCst);
        let _owned = OwnedValue(Arc::clone(&self.observation));
        match self.case {
            Case::Batches => {
                let source = context.primary_bytes();
                let mut decoded = context.vec("direct-decoded");
                for chunk in source[..6].as_chunks::<2>().0 {
                    context.charge_batch([
                        (ImportWorkClass::Records, 1),
                        (ImportWorkClass::Tokens, chunk.len() as u64),
                    ])?;
                    context.extend(&mut decoded, chunk)?;
                    self.observation.writes.fetch_add(1, Ordering::SeqCst);
                }
                assert_eq!(decoded.as_slice(), b"fixtur");
            }
            Case::Zero => {
                context
                    .charge_batch([(ImportWorkClass::Tokens, 0), (ImportWorkClass::Records, 0)])?;
            }
            Case::AtomicDenial | Case::ItemDenial => {
                let result = if self.case == Case::AtomicDenial {
                    context
                        .charge_batch([(ImportWorkClass::Records, 1), (ImportWorkClass::Tokens, 2)])
                } else {
                    context.charge_batch([
                        (
                            ImportWorkClass::LineBytes,
                            context.limits().max_line_bytes as u64 + 1,
                        ),
                        (ImportWorkClass::Tokens, 1),
                    ])
                };
                if result.is_ok() {
                    self.observation.writes.fetch_add(1, Ordering::SeqCst);
                    panic!("denied batch reached input-driven work");
                }
                // Swallowing a failed admission cannot make any later service or submit succeed.
                assert!(context.charge(ImportWorkClass::Tokens, 0).is_err());
                assert!(context.poll().is_err());
                assert!(support::submit_minimal_scene(context).is_err());
                return Ok(());
            }
            Case::CancelBetweenBatches => {
                context.charge(ImportWorkClass::Tokens, 1)?;
                self.observation.writes.fetch_add(1, Ordering::SeqCst);
                self.token.cancel();
                assert!(context.charge(ImportWorkClass::Tokens, 1).is_err());
                assert!(context.poll().is_err());
                assert!(support::submit_minimal_scene(context).is_err());
                return Ok(());
            }
            Case::Progress | Case::ObserverCancel | Case::ObserverPanic => {
                context.report_progress(
                    ImportProgressPhase::Decode,
                    ImportProgressUnit::WorkUnits,
                    0,
                    Some(2),
                )?;
                for completed in 1..=2 {
                    context.charge(ImportWorkClass::Tokens, 1)?;
                    self.observation.writes.fetch_add(1, Ordering::SeqCst);
                    let result = context.report_progress(
                        ImportProgressPhase::Decode,
                        ImportProgressUnit::WorkUnits,
                        completed,
                        Some(2),
                    );
                    if self.case != Case::Progress && completed == 1 {
                        assert!(result.is_err());
                        assert!(context.charge(ImportWorkClass::Tokens, 1).is_err());
                        assert!(context.backend_allowance(1).is_err());
                        let mut values = context.vec::<u8>("late-storage");
                        assert!(context.reserve(&mut values, 1).is_err());
                        assert!(support::submit_minimal_scene(context).is_err());
                        return Ok(());
                    }
                    result?;
                }
            }
            Case::SemanticError => {
                context.charge(ImportWorkClass::Tokens, 1)?;
                self.observation.writes.fetch_add(1, Ordering::SeqCst);
                return Err(context.resource_limit_exceeded("direct-semantic", 41));
            }
            Case::SyntaxError
            | Case::FormatError
            | Case::CodePanic
            | Case::DetailsPanic
            | Case::DropPanic
            | Case::CodeAndDropPanic
            | Case::FormatCancel => {
                if self.case == Case::SyntaxError {
                    context.charge_batch([
                        (ImportWorkClass::Records, 2),
                        (ImportWorkClass::Tokens, 6),
                    ])?;
                } else {
                    context.charge(ImportWorkClass::Tokens, 1)?;
                }
                self.observation.writes.fetch_add(1, Ordering::SeqCst);
                return Err(context.format_failure(Producer {
                    case: self.case,
                    observation: Arc::clone(&self.observation),
                    token: self.token.clone(),
                    marker: Rc::new(()),
                }));
            }
            Case::Panic | Case::PanicCancel => {
                context.charge(ImportWorkClass::Tokens, 1)?;
                self.observation.writes.fetch_add(1, Ordering::SeqCst);
                if self.case == Case::PanicCancel {
                    self.token.cancel();
                }
                panic!("direct importer body");
            }
            Case::SubmitError | Case::SubmitPanic | Case::CancelAfterSubmit => {}
        }
        support::submit_minimal_scene(context)?;
        self.observation.submitted.fetch_add(1, Ordering::SeqCst);
        match self.case {
            Case::SubmitError => Err(context.resource_limit_exceeded("after-submit", 17)),
            Case::SubmitPanic => panic!("importer panic after successful submit"),
            Case::CancelAfterSubmit => {
                self.token.cancel();
                Ok(())
            }
            _ => Ok(()),
        }
    }
}

fn plan(
    case: Case,
    observation: Arc<Observation>,
    token: CancellationToken,
    limits: ResourceLimits,
) -> ImportPlan {
    let mut builder = RegistryBuilder::new();
    builder
        .register(WorkImporter {
            case,
            observation,
            token,
        })
        .unwrap();
    builder
        .freeze(RegistryBuildLimits::default())
        .unwrap()
        .plan(
            &ImportRequest::new().with_caller_layer(ImportRequestLayer::new(
                ImportConfigOverlay::default()
                    .with_resource_limits(ResourceLimitsOverlay::from_limits(limits)),
            )),
            OptionCompileLimits::default(),
        )
        .unwrap()
}

#[allow(
    clippy::result_large_err,
    reason = "tests inspect complete retained failure evidence"
)]
fn operation_result<T>(result: ImportResult<T>) -> Result<T, ImportFailure> {
    result.map_err(|error| {
        error
            .into_operation_failure()
            .expect("session must have started")
    })
}

#[allow(
    clippy::result_large_err,
    reason = "tests inspect complete retained failure evidence"
)]
fn run(
    case: Case,
    limits: ResourceLimits,
) -> (Result<ImportReport, ImportFailure>, Arc<Observation>) {
    let observation = Arc::new(Observation::default());
    let token = CancellationToken::new();
    let plan = plan(case, Arc::clone(&observation), token.clone(), limits);
    let mut control = ImportOperationControl::default().with_cancellation(token);
    if matches!(
        case,
        Case::Progress | Case::ObserverCancel | Case::ObserverPanic
    ) {
        let observation = Arc::clone(&observation);
        control = control.with_progress_observer(
            move |event: ProgressEvent<ImportProgressPhase, ImportProgressUnit>| {
                if event.phase() == ImportProgressPhase::Decode
                    && event.unit() == ImportProgressUnit::WorkUnits
                {
                    observation.progress.lock().unwrap().push(event.completed());
                    if event.completed() == 1 {
                        match case {
                            Case::ObserverCancel => return ProgressDecision::Cancel,
                            Case::ObserverPanic => panic!("decode progress observer"),
                            _ => {}
                        }
                    }
                }
                ProgressDecision::Continue
            },
        );
    }
    let result = operation_result(plan.read_bytes(
        AssetPath::new("asset.direct-work").unwrap(),
        b"fixture",
        control,
    ));
    (result, observation)
}

fn assert_released(failure: &ImportFailure, observation: &Observation) {
    assert_eq!(observation.entries.load(Ordering::SeqCst), 1);
    assert_eq!(observation.owned_drops.load(Ordering::SeqCst), 1);
    assert_eq!(failure.ledger().current_live_bytes(), 0);
    assert_eq!(failure.ledger().active_reservations(), 0);
}

#[test]
fn bounded_batches_use_direct_storage_and_publish_owned_output() {
    let (report, observation) = run(Case::Batches, ResourceLimits::default());
    let report = report.unwrap();
    assert_eq!(observation.writes.load(Ordering::SeqCst), 3);
    assert_eq!(observation.owned_drops.load(Ordering::SeqCst), 1);
    assert_eq!(observation.submitted.load(Ordering::SeqCst), 1);
    assert_eq!(report.last_completed().phase(), ImportPhase::Validated);
    for (dimension, expected) in [(ImportDimension::Tokens, 6), (ImportDimension::Records, 3)] {
        let evidence = report.ledger().dimension(dimension).unwrap();
        assert_eq!(evidence.attempted(), expected);
        assert_eq!(evidence.consumed(), 0, "parser admission is not completion");
    }
    let (scene, _) = report.into_parts();
    assert_eq!(scene.nodes().count(), 0);
    assert!(scene.roots().next().is_none());
}

#[test]
fn zero_batch_charges_do_not_invent_source_elements() {
    let (report, _) = run(Case::Zero, ResourceLimits::default());
    let report = report.unwrap();
    for dimension in [ImportDimension::Tokens, ImportDimension::Records] {
        assert_eq!(report.ledger().dimension(dimension).unwrap().attempted(), 0);
    }
}

#[test]
fn exact_batch_budget_succeeds_and_one_less_stops_before_the_next_write() {
    let mut limits = ResourceLimits::default();
    limits.max_tokens = 6;
    let (report, observation) = run(Case::Batches, limits.clone());
    let report = report.expect("six tokens admit all three bounded source batches");
    assert_eq!(observation.writes.load(Ordering::SeqCst), 3);
    assert_eq!(observation.submitted.load(Ordering::SeqCst), 1);
    assert_eq!(
        report
            .ledger()
            .dimension(ImportDimension::Tokens)
            .unwrap()
            .attempted(),
        6
    );

    limits.max_tokens = 5;
    let (failure, observation) = run(Case::Batches, limits);
    let failure = failure.expect_err("the third batch exceeds the attempted token limit");
    assert_eq!(observation.writes.load(Ordering::SeqCst), 2);
    assert_eq!(observation.submitted.load(Ordering::SeqCst), 0);
    assert!(matches!(failure.cause(), ImportCause::Scope(abort)
    if matches!(abort.cause(), ScopeAbortCause::Ledger(baozi_import::LedgerCause::LimitExceeded {
        dimension: ImportDimension::Tokens, limit: 5, ..
    }))));
    let tokens = failure.ledger().dimension(ImportDimension::Tokens).unwrap();
    assert_eq!(tokens.attempted(), 6);
    assert_eq!(
        tokens.consumed(),
        0,
        "admission must not fabricate parser completion"
    );
    assert_released(&failure, &observation);
}

#[test]
fn syntax_failure_inside_an_admitted_batch_does_not_claim_body_completion() {
    let (failure, observation) = run(Case::SyntaxError, ResourceLimits::default());
    let failure = failure.unwrap_err();
    assert_eq!(observation.writes.load(Ordering::SeqCst), 1);
    assert_eq!(observation.submitted.load(Ordering::SeqCst), 0);
    let ImportCause::Format(envelope) = failure.cause() else {
        panic!("the original syntax failure must remain format-owned");
    };
    assert_eq!(envelope.code(), "test.direct_format");
    for (dimension, admitted) in [(ImportDimension::Tokens, 6), (ImportDimension::Records, 2)] {
        let evidence = failure.ledger().dimension(dimension).unwrap();
        assert_eq!(evidence.attempted(), admitted);
        assert_eq!(
            evidence.consumed(),
            0,
            "an admitted batch can fail after one source action"
        );
    }
    assert_released(&failure, &observation);
}

#[test]
fn admission_rejects_before_source_work_and_swallowed_failures_stay_terminal() {
    for case in [Case::AtomicDenial, Case::ItemDenial] {
        let mut limits = ResourceLimits::default();
        limits.max_tokens = 1;
        let (failure, observation) = run(case, limits);
        let failure = failure.unwrap_err();
        assert_eq!(observation.writes.load(Ordering::SeqCst), 0);
        assert_eq!(observation.submitted.load(Ordering::SeqCst), 0);
        assert!(matches!(failure.cause(), ImportCause::Scope(_)));
        if case == Case::ItemDenial {
            assert!(
                matches!(failure.cause(), ImportCause::Scope(abort) if matches!(abort.cause(), ScopeAbortCause::ResourceLimit { resource: "line-bytes", .. }))
            );
        }
        assert_released(&failure, &observation);
    }
}

#[test]
fn cancellation_between_batches_blocks_later_work_and_submission() {
    let (failure, observation) = run(Case::CancelBetweenBatches, ResourceLimits::default());
    let failure = failure.unwrap_err();
    assert_eq!(observation.writes.load(Ordering::SeqCst), 1);
    assert_eq!(observation.submitted.load(Ordering::SeqCst), 0);
    assert!(
        matches!(failure.cause(), ImportCause::Scope(abort) if matches!(abort.cause(), ScopeAbortCause::Control(_)))
    );
    assert_eq!(failure.cause().owner(), CauseOwner::Operation);
    assert_eq!(
        failure
            .ledger()
            .dimension(ImportDimension::Tokens)
            .unwrap()
            .attempted(),
        1
    );
    assert_released(&failure, &observation);
}

#[test]
fn progress_reports_survive_without_execution_frames() {
    let (report, observation) = run(Case::Progress, ResourceLimits::default());
    let report = report.unwrap();
    assert_eq!(*observation.progress.lock().unwrap(), [0, 1, 2]);
    assert_eq!(observation.writes.load(Ordering::SeqCst), 2);
    assert_eq!(
        report
            .ledger()
            .dimension(ImportDimension::Tokens)
            .unwrap()
            .attempted(),
        2
    );
    assert_eq!(report.last_completed().phase(), ImportPhase::Validated);
}

#[test]
fn observer_cancellation_and_panic_stop_reuse_without_publishing() {
    for (case, expected) in [
        (
            Case::ObserverCancel,
            ControlCause::Cancelled {
                origin: CancellationOrigin::Observer,
            },
        ),
        (Case::ObserverPanic, ControlCause::ObserverPanicked),
    ] {
        let (failure, observation) = run(case, ResourceLimits::default());
        let failure = failure.unwrap_err();
        assert_eq!(*observation.progress.lock().unwrap(), [0, 1]);
        assert_eq!(observation.writes.load(Ordering::SeqCst), 1);
        assert_eq!(observation.submitted.load(Ordering::SeqCst), 0);
        assert!(
            matches!(failure.cause(), ImportCause::Scope(abort) if matches!(abort.cause(), ScopeAbortCause::Control(cause) if cause == &expected))
        );
        assert_eq!(failure.cause().owner(), CauseOwner::Operation);
        assert_eq!(
            failure
                .ledger()
                .dimension(ImportDimension::Tokens)
                .unwrap()
                .attempted(),
            1
        );
        assert_released(&failure, &observation);
    }
}

#[test]
fn format_evidence_keeps_original_fields_and_disposes_the_non_send_producer_once() {
    for case in [
        Case::FormatError,
        Case::CodePanic,
        Case::DetailsPanic,
        Case::DropPanic,
        Case::CodeAndDropPanic,
        Case::FormatCancel,
    ] {
        let (failure, observation) = run(case, ResourceLimits::default());
        let failure = failure.unwrap_err();
        assert_eq!(observation.writes.load(Ordering::SeqCst), 1);
        assert_eq!(observation.producer_drops.load(Ordering::SeqCst), 1);
        assert_eq!(observation.code.load(Ordering::SeqCst), 1);
        assert_eq!(
            observation.details.load(Ordering::SeqCst),
            usize::from(!matches!(case, Case::CodePanic | Case::CodeAndDropPanic))
        );
        let code = match case {
            Case::FormatError => {
                let ImportCause::Format(envelope) = failure.cause() else {
                    panic!("original format evidence")
                };
                assert_eq!(envelope.code(), "test.direct_format");
                assert_eq!(envelope.details().len(), 2);
                assert_eq!(
                    (envelope.details()[0].key(), envelope.details()[0].value()),
                    ("line", FormatFailureDetailValue::Unsigned(7))
                );
                assert_eq!(
                    (envelope.details()[1].key(), envelope.details()[1].value()),
                    ("column", FormatFailureDetailValue::Unsigned(11))
                );
                None
            }
            Case::CodePanic | Case::CodeAndDropPanic => Some("format-failure-code-panicked"),
            Case::DetailsPanic => Some("format-failure-detail-panicked"),
            Case::DropPanic => Some("format-failure-producer-drop-panicked"),
            Case::FormatCancel => {
                assert!(
                    matches!(failure.cause(), ImportCause::Scope(abort) if matches!(abort.cause(), ScopeAbortCause::Control(_)))
                );
                None
            }
            _ => unreachable!(),
        };
        if let Some(code) = code {
            assert!(
                matches!(failure.cause(), ImportCause::Scope(abort) if matches!(abort.cause(), ScopeAbortCause::TrustedExtension { code: actual, .. } if *actual == code))
            );
        }
        assert_released(&failure, &observation);
    }
}

#[test]
fn semantic_error_retains_its_original_resource_and_limit() {
    let (failure, observation) = run(Case::SemanticError, ResourceLimits::default());
    let failure = failure.unwrap_err();
    assert!(
        matches!(failure.cause(), ImportCause::Scope(abort) if matches!(abort.cause(), ScopeAbortCause::ResourceLimit { resource: "direct-semantic", limit: 41 }))
    );
    assert_released(&failure, &observation);
}

#[test]
fn submit_then_error_panic_or_cancel_cannot_publish_the_private_scene() {
    for case in [
        Case::SubmitError,
        Case::SubmitPanic,
        Case::CancelAfterSubmit,
    ] {
        let (failure, observation) = run(case, ResourceLimits::default());
        let failure = failure.unwrap_err();
        assert_eq!(observation.submitted.load(Ordering::SeqCst), 1);
        assert_eq!(failure.last_completed().phase(), ImportPhase::Validated);
        match case {
            Case::SubmitError => assert!(
                matches!(failure.cause(), ImportCause::Scope(abort) if matches!(abort.cause(), ScopeAbortCause::ResourceLimit { resource: "after-submit", limit: 17 }))
            ),
            Case::SubmitPanic => assert!(matches!(
                failure.cause(),
                ImportCause::TrustedExtension {
                    boundary: TrustedExtensionBoundary::Importer,
                    code: "importer-panicked"
                }
            )),
            Case::CancelAfterSubmit => assert!(
                matches!(failure.cause(), ImportCause::Scope(abort) if matches!(abort.cause(), ScopeAbortCause::Control(_)))
            ),
            _ => unreachable!(),
        }
        assert_released(&failure, &observation);
    }
}

#[test]
fn importer_unwind_poisons_the_registration_and_disposes_private_values() {
    for case in [Case::Panic, Case::PanicCancel] {
        let observation = Arc::new(Observation::default());
        let token = CancellationToken::new();
        let plan = plan(
            case,
            Arc::clone(&observation),
            token.clone(),
            ResourceLimits::default(),
        );
        let failure = operation_result(plan.read_bytes(
            AssetPath::new("asset.direct-work").unwrap(),
            b"fixture",
            ImportOperationControl::default().with_cancellation(token),
        ))
        .unwrap_err();
        if case == Case::PanicCancel {
            assert!(
                matches!(failure.cause(), ImportCause::Scope(abort) if matches!(abort.cause(), ScopeAbortCause::Control(_)))
            );
        } else {
            assert!(matches!(
                failure.cause(),
                ImportCause::TrustedExtension {
                    boundary: TrustedExtensionBoundary::Importer,
                    code: "importer-panicked"
                }
            ));
        }
        assert_released(&failure, &observation);
        let repeated = operation_result(plan.read_bytes(
            AssetPath::new("asset.direct-work").unwrap(),
            b"fixture",
            ImportOperationControl::default(),
        ))
        .unwrap_err();
        assert!(matches!(
            repeated.cause(),
            ImportCause::Detection(DetectionFailure::NoSelection {
                had_match: false,
                had_inconclusive: false,
                had_fault: true
            })
        ));
        let [evidence] = repeated.detection_evidence() else {
            panic!("one poisoned registration")
        };
        let DetectionOutcome::Fault(fault) = evidence.outcome() else {
            panic!("poisoned detector cannot run")
        };
        assert_eq!(fault.code(), DetectionFaultCode::ExtensionPoisoned);
        assert_eq!(observation.entries.load(Ordering::SeqCst), 1);
        assert_eq!(repeated.ledger().current_live_bytes(), 0);
        assert_eq!(repeated.ledger().active_reservations(), 0);
    }
}
