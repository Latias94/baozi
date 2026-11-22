use crate::asset_open::{AssetOpenContext, open_asset};
use crate::dependency::{
    DenyDependencies, DependencyOriginIssuer, DependencyResolver, ResolverBinding,
};
use crate::diagnostic::DiagnosticSink;
use crate::error::{ImportCause, ScopeAbort, ScopeAbortCause, TrustedExtensionBoundary};
use crate::format::discard_untrusted_panic_payload;
use crate::ledger::{
    ImportDimension, ImportOperationControl, ImportProgressPhase, ImportProgressUnit,
    ImportResourceUsage, ImportTerminalCause, ImportTerminalFailureClass,
    tighten_selected_format_limits,
};
use crate::loss::ImportLossEvidence;
use crate::metered_storage::AccountedVec;
use crate::outcome::{
    AccountedErrorContext, DetectionEvidence, ImportFailure, ImportFailureParts,
    ImportInitializationError, ImportPhase, ImportPhaseEvidence, ImportReport, ImportReportParts,
    ImportResult, ImportRunError,
};
use crate::primary::{BoundPrimary, PrimaryInput};
use crate::registry::{ParseInvocationError, RegistryEntry};
use crate::request::ImportPlan;
use crate::resource_graph::{PendingImportResources, ResourceGraph};
use crate::scope::{
    FailureEvidenceStorage, ParseContext, ParseContextParts, ParseFailureKind,
    acquire_asset_snapshot,
};
use crate::source_scope::PendingSourceScopeRecord;
use crate::store::ImportParserOutcome;
use crate::store::{
    ImportRootExecution, ImportStoreFailureCauseAuthority, ImportStoreReservation,
    ImportStoreSceneBoundary, ImportStoreSessionOwner, ImportStoreTerminalOutcome, finish_scene,
    try_import_store_plan,
};
use baozi_core::FormatId;
use baozi_io::{__semantic_identity::same_authority_resolver_v1, AssetIo, AssetPath};
use baozi_operation::{ControlCause, LedgerLimits};
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;

mod selection;

/// Source metadata borrowed for a synchronous detector invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReadHint<'source> {
    source: Option<&'source AssetPath>,
    extension: Option<&'source str>,
}

impl<'source> ReadHint<'source> {
    pub fn from_source(source: &'source AssetPath) -> Self {
        Self {
            source: Some(source),
            extension: source.extension(),
        }
    }

    pub fn source(&self) -> Option<&AssetPath> {
        self.source
    }

    pub fn extension(&self) -> Option<&str> {
        self.extension
    }
}

/// Imports through one session using the primary authority for dependencies.
#[allow(
    clippy::result_large_err,
    reason = "terminal import failures retain complete bounded session evidence without heap indirection"
)]
pub fn import_asset(
    request: &ImportPlan,
    io: &dyn AssetIo,
    source: AssetPath,
    control: ImportOperationControl,
) -> ImportResult<ImportReport> {
    run_import_session(
        request,
        source,
        PrimaryInput::Asset(io),
        ResolverBinding::registered(same_authority_resolver_v1()),
        control,
        try_import_store_plan(request.limits()),
    )
}

/// Imports through one session and an explicit dependency authority policy.
#[allow(
    clippy::result_large_err,
    reason = "terminal import failures retain complete bounded session evidence without heap indirection"
)]
pub fn import_asset_with_resolver(
    request: &ImportPlan,
    io: &dyn AssetIo,
    source: AssetPath,
    resolver: &dyn DependencyResolver,
    control: ImportOperationControl,
) -> ImportResult<ImportReport> {
    run_import_session(
        request,
        source,
        PrimaryInput::Asset(io),
        ResolverBinding::custom(resolver),
        control,
        try_import_store_plan(request.limits()),
    )
}

/// Imports an immutable caller-owned byte slice through one directly admitted primary snapshot.
///
/// Direct byte imports have no secondary asset authority. Dependency access is denied, and callers
/// must allow [`ImportLossKind::OptionalDependencyUnavailable`](crate::ImportLossKind) in the
/// uncompiled request to authorize lossy omission of unavailable optional sidecars.
#[allow(
    clippy::result_large_err,
    reason = "terminal import failures retain complete bounded session evidence without heap indirection"
)]
pub fn import_bytes(
    request: &ImportPlan,
    source: AssetPath,
    bytes: &[u8],
    control: ImportOperationControl,
) -> ImportResult<ImportReport> {
    let plan = try_import_store_plan(request.limits());
    run_import_session(
        request,
        source,
        PrimaryInput::Borrowed(bytes),
        ResolverBinding::custom(&DenyDependencies),
        control,
        plan,
    )
}

#[allow(
    clippy::result_large_err,
    reason = "the outer frame retains the complete owned import evidence through body cleanup"
)]
fn run_import_session<'io, 'input>(
    request: &'io ImportPlan,
    source: AssetPath,
    input: PrimaryInput<'io, 'input>,
    resolver: ResolverBinding<'io>,
    control: ImportOperationControl,
    plan: Result<LedgerLimits<ImportDimension>, ImportInitializationError>,
) -> ImportResult<ImportReport> {
    let limits = plan.map_err(ImportRunError::initialization)?;
    let store = ImportStoreSessionOwner::try_new(control, limits)
        .map_err(ImportRunError::initialization)?;
    let mut data = ImportSessionData::new(request, source);
    let (finish, staging, report) = {
        #[cfg(feature = "tracing")]
        let _span = tracing::info_span!("baozi.import").entered();
        let mut session = ImportSession::new(request, resolver, &mut data, store);
        let execution = session.execute(input);
        let store = session.store;
        let staging = data.stage_execution(execution);
        let outcome = match &staging {
            ImportSessionStaging::Success { .. } => ImportParserOutcome::Accepted,
            ImportSessionStaging::Failure { .. } => ImportParserOutcome::Rejected,
        };
        let report = data.into_terminal_report();
        (store.into_finish(outcome), staging, report)
    };
    let terminal = finish_scene(finish).map_err(ImportRunError::finalization)?;
    match staging {
        ImportSessionStaging::Success {
            format,
            observation,
            resources,
        } => finish_success(terminal, format, observation, resources, report),
        ImportSessionStaging::Failure {
            selected_format,
            cause,
        } => finish_failure(terminal, selected_format, cause, report),
    }
}

struct ImportSession<'a, 'session> {
    request: &'a ImportPlan,
    resolver: ResolverBinding<'a>,
    data: &'session mut ImportSessionData<'a>,
    store: ImportStoreSessionOwner,
}

struct ImportSessionData<'plan> {
    source: AssetPath,
    dependency_origin_issuer: DependencyOriginIssuer,
    diagnostics: RefCell<DiagnosticSink>,
    resource_graph: RefCell<ResourceGraph>,
    optional_dependency_evidence: RefCell<AccountedVec<crate::OptionalDependencyEvidence>>,
    loss_evidence: RefCell<AccountedVec<ImportLossEvidence>>,
    source_scope_record: RefCell<Option<PendingSourceScopeRecord>>,
    terminal: RefCell<Option<ScopeAbortCause>>,
    format_failure_storage: RefCell<FailureEvidenceStorage>,
    selected: Option<&'plan Arc<crate::FormatDescriptor>>,
    detection: AccountedVec<DetectionEvidence>,
    last_completed: ImportPhaseEvidence,
}

#[allow(
    clippy::large_enum_variant,
    reason = "owned resource observations and original accounted cause remain inline through retained body cleanup"
)]
enum ImportSessionStaging {
    Success {
        format: Arc<crate::FormatDescriptor>,
        observation: usize,
        resources: PendingImportResources,
    },
    Failure {
        selected_format: Option<FormatId>,
        cause: TerminalFailureCause,
    },
}

impl ImportSessionData<'_> {
    fn new(request: &ImportPlan, source: AssetPath) -> Self {
        Self {
            source,
            dependency_origin_issuer: DependencyOriginIssuer::new(),
            diagnostics: RefCell::new(DiagnosticSink::new(
                request.limits().max_diagnostics,
                request.limits().max_diagnostic_bytes,
                request.limits().max_diagnostic_message_bytes,
                request.limits().max_attempted_diagnostic_bytes,
            )),
            resource_graph: RefCell::new(ResourceGraph::new(request.limits())),
            optional_dependency_evidence: RefCell::new(AccountedVec::new()),
            loss_evidence: RefCell::new(AccountedVec::new()),
            source_scope_record: RefCell::new(None),
            terminal: RefCell::new(None),
            format_failure_storage: RefCell::new(FailureEvidenceStorage::default()),
            selected: None,
            detection: AccountedVec::new(),
            last_completed: ImportPhaseEvidence::new(ImportPhase::SessionCreated),
        }
    }
}

impl<'a, 'session> ImportSession<'a, 'session> {
    fn new(
        request: &'a ImportPlan,
        resolver: ResolverBinding<'a>,
        data: &'session mut ImportSessionData<'a>,
        store: ImportStoreSessionOwner,
    ) -> Self {
        Self {
            request,
            resolver,
            data,
            store,
        }
    }

    fn execute(
        &mut self,
        input: PrimaryInput<'a, '_>,
    ) -> Result<(&'a Arc<crate::FormatDescriptor>, usize), ImportCause> {
        let primary = match input {
            PrimaryInput::Asset(io) => self.bind_primary(io)?,
            PrimaryInput::Borrowed(bytes) => self.bind_primary_bytes(bytes)?,
        };
        let selection::DetectedEntry { entry, observation } =
            self.select_format(primary.bytes())?;
        self.data.selected = Some(entry.descriptor());
        self.parse_selected(&primary, &entry)?;
        Ok((entry.descriptor(), observation))
    }

    fn bind_primary(
        &mut self,
        io: &'a dyn AssetIo,
    ) -> Result<BoundPrimary<'a, 'static>, ImportCause> {
        self.poll_boundary()?;
        self.charge_open_attempt()?;
        let expected_domain =
            catch_unwind(AssertUnwindSafe(|| io.authority_domain())).map_err(|payload| {
                discard_untrusted_panic_payload(payload);
                ImportCause::TrustedExtension {
                    boundary: TrustedExtensionBoundary::AssetIo,
                    code: "primary-authority-panicked",
                }
            })?;
        let (opened, backend_hard_limit) = self.store.with_root_execution(|exec| {
            let opened = open_asset(exec, io, &self.data.source, AssetOpenContext::Primary)
                .map_err(|cause| match cause {
                    ScopeAbortCause::TrustedExtension { boundary, code } => {
                        ImportCause::TrustedExtension { boundary, code }
                    }
                    cause => Self::scope_cause(cause),
                })?;
            if !opened
                .asset()
                .matches_identity(&expected_domain, &self.data.source)
            {
                return Err(ImportCause::TrustedExtension {
                    boundary: TrustedExtensionBoundary::AssetIo,
                    code: "primary-open-identity-mismatch",
                });
            }
            let backend_hard_limit = opened.asset().backend_hard_limit();
            exec.charge_consumed(ImportDimension::AssetOpen, 1)
                .map_err(store_cause)?;
            Ok((opened, backend_hard_limit))
        })?;
        let snapshot = self
            .store
            .with_root_execution(|exec| {
                acquire_asset_snapshot(
                    exec,
                    opened,
                    ImportProgressPhase::AcquirePrimary,
                    ImportDimension::PrimaryBytes,
                    self.request.limits().max_primary_asset_bytes,
                    self.request.limits().max_total_asset_bytes,
                )
            })
            .map_err(Self::scope_cause)?;
        self.store
            .with_root_execution(|exec| {
                self.data
                    .resource_graph
                    .get_mut()
                    .bind_primary(exec, &self.data.source, snapshot.bytes().len())
                    .map_err(|cause| cause.into_scope_cause())
            })
            .map_err(Self::scope_cause)?;
        self.data.last_completed = ImportPhaseEvidence::new(ImportPhase::PrimaryBound);
        Ok(BoundPrimary::Asset {
            io,
            authority: expected_domain,
            snapshot,
            backend_hard_limit,
        })
    }

    fn bind_primary_bytes<'input>(
        &mut self,
        bytes: &'input [u8],
    ) -> Result<BoundPrimary<'a, 'input>, ImportCause> {
        let byte_count = u64::try_from(bytes.len()).map_err(|_| {
            Self::scope_cause(ScopeAbortCause::ResourceLimit {
                resource: "asset-bytes",
                limit: self.request.limits().max_primary_asset_bytes,
            })
        })?;
        self.store.with_root_execution(|exec| {
            exec.charge_attempted_group(
                [
                    ImportDimension::PrimaryBytes,
                    ImportDimension::TotalAssetBytes,
                ],
                [byte_count; 2],
            )
            .map_err(store_cause)?;
            exec.charge_consumed_batch(&[
                (ImportDimension::PrimaryBytes, byte_count),
                (ImportDimension::TotalAssetBytes, byte_count),
            ])
            .map_err(store_cause)?;
            self.data
                .resource_graph
                .get_mut()
                .bind_primary(exec, &self.data.source, bytes.len())
                .map_err(|cause| Self::scope_cause(cause.into_scope_cause()))?;
            exec.report_progress(
                ImportProgressPhase::AcquirePrimary,
                ImportProgressUnit::Bytes,
                byte_count,
                Some(byte_count),
            )
            .map_err(store_cause)
        })?;
        self.data.last_completed = ImportPhaseEvidence::new(ImportPhase::PrimaryBound);
        Ok(BoundPrimary::Borrowed(bytes))
    }

    fn select_format(&mut self, bytes: &[u8]) -> Result<selection::DetectedEntry<'a>, ImportCause> {
        #[cfg(feature = "tracing")]
        let _span = tracing::info_span!("baozi.detect").entered();

        self.poll_boundary()?;
        let selected = selection::select(self.request, self.data, bytes, &mut self.store)?;
        self.data.last_completed = ImportPhaseEvidence::new(ImportPhase::SelectionCompleted);
        Ok(selected)
    }

    fn parse_selected(
        &mut self,
        primary: &BoundPrimary<'a, '_>,
        entry: &RegistryEntry<'a>,
    ) -> Result<(), ImportCause> {
        #[cfg(feature = "tracing")]
        let _span = tracing::info_span!("baozi.parse").entered();

        let requested_limits = self.request.limits();
        let effective_limits = requested_limits.effective_for_selected_format(
            entry.descriptor().text_profile(),
            primary.backend_hard_limit(),
        );
        // Entering this root loan polls before tightening the selected format's limits.
        self.store
            .with_root_execution(|exec| {
                tighten_selected_format_limits(exec, requested_limits, &effective_limits)
            })
            .map_err(|cause| Self::scope_cause(cause.into_scope_abort_cause()))?;
        let invocation = self.request.invocation_for(entry).ok_or_else(|| {
            Self::scope_cause(ScopeAbortCause::DescriptorContract {
                code: "foreign-import-plan-invocation",
            })
        })?;
        let (parsed, latched) = {
            let mut context = ParseContext::new(ParseContextParts {
                descriptor: entry.descriptor(),
                primary: primary.view(&self.data.source),
                resolver: self.resolver,
                dependency_origin_issuer: &self.data.dependency_origin_issuer,
                conformance_policy: self.request.config().conformance_policy(),
                loss_policy: self.request.config().loss_policy(),
                limits: &effective_limits,
                store_owner: &mut self.store,
                diagnostics: &self.data.diagnostics,
                resource_graph: &self.data.resource_graph,
                optional_dependency_evidence: &self.data.optional_dependency_evidence,
                loss_evidence: &self.data.loss_evidence,
                source_scope_record: &self.data.source_scope_record,
                format_failure_storage: &self.data.format_failure_storage,
                terminal: &self.data.terminal,
            });
            let parsed = invocation.parse(&mut context);
            let latched = context.take_terminal_abort();
            (parsed, latched)
        };
        let completed_boundary = self.store.completed_scene_boundary();
        match completed_boundary {
            Some(ImportStoreSceneBoundary::DraftBuilt) => {
                self.data.last_completed = ImportPhaseEvidence::new(ImportPhase::DraftBuilt);
            }
            Some(ImportStoreSceneBoundary::Validated) => {
                self.data.last_completed = ImportPhaseEvidence::new(ImportPhase::Validated);
            }
            None => {}
        }
        let post_parse_poll = self
            .store
            .poll_parser_boundary()
            .map_err(|cause| Self::scope_cause(cause.into_scope_abort_cause()));
        if let Some(abort) = latched {
            return Err(ImportCause::Scope(abort));
        }
        post_parse_poll?;
        match parsed {
            Err(ParseInvocationError::ExtensionPanicked) => {
                return Err(ImportCause::TrustedExtension {
                    boundary: TrustedExtensionBoundary::Importer,
                    code: "importer-panicked",
                });
            }
            Err(ParseInvocationError::ExtensionPoisoned) => {
                return Err(ImportCause::TrustedExtension {
                    boundary: TrustedExtensionBoundary::Importer,
                    code: "importer-poisoned",
                });
            }
            Ok(Err(failure)) => match failure.into_kind() {
                ParseFailureKind::Scope => {
                    return Err(Self::scope_cause(ScopeAbortCause::DescriptorContract {
                        code: "scope-failure-without-terminal-cause",
                    }));
                }
                ParseFailureKind::Format(envelope) => {
                    if !self.data.format_failure_storage.borrow().format_captured
                        || !envelope.has_storage()
                    {
                        return Err(Self::scope_cause(ScopeAbortCause::DescriptorContract {
                            code: "format-failure-without-storage-reservation",
                        }));
                    }
                    return Err(ImportCause::Format(envelope));
                }
            },
            Ok(Ok(())) => {
                if self.data.format_failure_storage.borrow().is_active() {
                    return Err(Self::scope_cause(ScopeAbortCause::DescriptorContract {
                        code: "format-failure-was-swallowed",
                    }));
                }
                if entry.is_poisoned() {
                    return Err(ImportCause::TrustedExtension {
                        boundary: TrustedExtensionBoundary::Importer,
                        code: "importer-poisoned",
                    });
                }
            }
        }
        if !matches!(
            completed_boundary,
            Some(ImportStoreSceneBoundary::Validated)
        ) {
            return Err(Self::scope_cause(ScopeAbortCause::DescriptorContract {
                code: "parse-success-without-validated-scene",
            }));
        }
        Ok(())
    }

    fn poll_boundary(&mut self) -> Result<(), ImportCause> {
        self.store
            .with_root_execution(|exec| exec.poll())
            .map_err(store_cause)
    }

    fn charge_open_attempt(&mut self) -> Result<(), ImportCause> {
        self.store
            .with_root_execution(|exec| exec.charge_attempted(ImportDimension::AssetOpen, 1))
            .map_err(store_cause)
    }

    fn scope_cause(cause: ScopeAbortCause) -> ImportCause {
        ImportCause::Scope(ScopeAbort::new(cause))
    }
}

impl ImportSessionData<'_> {
    fn stage_execution(
        &mut self,
        execution: Result<(&Arc<crate::FormatDescriptor>, usize), ImportCause>,
    ) -> ImportSessionStaging {
        let result = execution.and_then(|(format, observation)| {
            let resources = self
                .resource_graph
                .get_mut()
                .take_resources()
                .map_err(|cause| ImportCause::Scope(ScopeAbort::new(cause.into_scope_cause())))?;
            Ok(ImportSessionStaging::Success {
                format: Arc::clone(format),
                observation,
                resources,
            })
        });
        match result {
            Ok(staging) => staging,
            Err(cause) => ImportSessionStaging::Failure {
                selected_format: self.selected.map(|format| format.id().clone()),
                cause: self.take_failure_cause(cause),
            },
        }
    }

    fn into_terminal_report(self) -> TerminalReportEvidence {
        let Self {
            source,
            last_completed,
            resource_graph,
            diagnostics,
            detection,
            optional_dependency_evidence,
            loss_evidence,
            source_scope_record,
            ..
        } = self;
        drop(resource_graph);
        let (diagnostics, diagnostic_summary) =
            diagnostics.into_inner().into_terminal().into_parts();
        TerminalReportEvidence {
            source,
            last_completed,
            detection,
            diagnostics,
            diagnostic_summary,
            optional_dependency_evidence: optional_dependency_evidence.into_inner(),
            loss_evidence: loss_evidence.into_inner(),
            source_scope_record: source_scope_record.into_inner(),
        }
    }

    fn take_failure_cause(&mut self, cause: ImportCause) -> TerminalFailureCause {
        TerminalFailureCause {
            context: AccountedErrorContext::new(
                cause,
                self.format_failure_storage.get_mut().reservation.take(),
            ),
            terminal_control_cause: None,
        }
    }
}

#[allow(clippy::result_large_err)]
fn finish_success(
    terminal: ImportStoreTerminalOutcome,
    format: Arc<crate::FormatDescriptor>,
    observation: usize,
    resources: PendingImportResources,
    staging: TerminalReportEvidence,
) -> ImportResult<ImportReport> {
    match terminal {
        ImportStoreTerminalOutcome::Success { scene, evidence } => {
            let TerminalReportEvidence {
                source,
                last_completed,
                detection,
                diagnostics,
                diagnostic_summary,
                optional_dependency_evidence,
                loss_evidence,
                source_scope_record,
            } = staging;
            Ok(ImportReport::from_parts(ImportReportParts {
                scene,
                format,
                selected_detection: detection
                    .into_iter()
                    .nth(observation)
                    .expect("the selector recorded the accepted detector outcome"),
                diagnostics,
                diagnostic_summary,
                optional_dependency_evidence,
                loss_evidence,
                source_scope_record,
                resources: resources.into_resources(source),
                resource_usage: evidence,
                last_completed,
            }))
        }
        ImportStoreTerminalOutcome::Failure {
            evidence,
            control_cause,
            cause_authority,
        } => {
            let cause = select_terminal_failure_cause(
                TerminalFailureCause {
                    context: AccountedErrorContext::new(operation_terminal_cause(&evidence), None),
                    terminal_control_cause: None,
                },
                &evidence,
                control_cause,
                cause_authority,
            );
            Err(ImportRunError::operation(terminal_failure(
                cause,
                Some(format.id().clone()),
                staging,
                evidence,
            )))
        }
    }
}

#[allow(
    clippy::result_large_err,
    reason = "import failures retain the linear terminal owner without post-terminal allocation"
)]
fn finish_failure(
    terminal: ImportStoreTerminalOutcome,
    selected_format: Option<FormatId>,
    cause: TerminalFailureCause,
    staging: TerminalReportEvidence,
) -> ImportResult<ImportReport> {
    let failure = match terminal {
        ImportStoreTerminalOutcome::Success { .. } => {
            unreachable!("a failed import cannot publish a canonical Scene");
        }
        ImportStoreTerminalOutcome::Failure {
            evidence,
            control_cause,
            cause_authority,
        } => {
            let cause =
                select_terminal_failure_cause(cause, &evidence, control_cause, cause_authority);
            terminal_failure(cause, selected_format, staging, evidence)
        }
    };
    Err(ImportRunError::operation(failure))
}

struct TerminalReportEvidence {
    source: AssetPath,
    last_completed: ImportPhaseEvidence,
    detection: AccountedVec<DetectionEvidence>,
    diagnostics: crate::diagnostic::RetainedDiagnostics,
    diagnostic_summary: crate::DiagnosticSummary,
    optional_dependency_evidence: AccountedVec<crate::OptionalDependencyEvidence>,
    loss_evidence: AccountedVec<ImportLossEvidence>,
    source_scope_record: Option<PendingSourceScopeRecord>,
}

fn operation_terminal_cause(evidence: &ImportResourceUsage) -> ImportCause {
    match evidence.terminal_cause() {
        ImportTerminalCause::Failure(failure) => ImportCause::OperationTerminal(failure),
        ImportTerminalCause::Success => {
            unreachable!("a failure owner cannot retain a successful terminal cause")
        }
    }
}

fn select_terminal_failure_cause(
    mut original: TerminalFailureCause,
    evidence: &ImportResourceUsage,
    control_cause: Option<ControlCause>,
    cause_authority: ImportStoreFailureCauseAuthority,
) -> TerminalFailureCause {
    let validation_error = match cause_authority {
        ImportStoreFailureCauseAuthority::SceneValidation(detail) => Some(detail),
        _ => original.context.cause().scene_validation_error().copied(),
    };
    if let Some(detail) = validation_error {
        original
            .context
            .replace_cause(ImportCause::SceneValidation(detail));
        original.terminal_control_cause = control_cause;
        return original;
    }
    if let Some(cause) = control_cause {
        if matches!(
            evidence.terminal_cause(),
            ImportTerminalCause::Failure(failure)
                if failure.class() == ImportTerminalFailureClass::Control
        ) {
            original
                .context
                .replace_cause(ImportCause::Scope(ScopeAbort::new(
                    ScopeAbortCause::Control(cause),
                )));
            return original;
        }
        original.terminal_control_cause = Some(cause);
    }
    match cause_authority {
        ImportStoreFailureCauseAuthority::OriginalImport => {}
        ImportStoreFailureCauseAuthority::OperationTerminal => original
            .context
            .replace_cause(operation_terminal_cause(evidence)),
        ImportStoreFailureCauseAuthority::SceneValidation(detail) => {
            original
                .context
                .replace_cause(ImportCause::SceneValidation(detail));
        }
    }
    original
}

fn terminal_failure(
    cause: TerminalFailureCause,
    selected_format: Option<FormatId>,
    report: TerminalReportEvidence,
    resource_usage: crate::ImportResourceUsage,
) -> ImportFailure {
    let TerminalFailureCause {
        context: cause,
        terminal_control_cause,
    } = cause;
    let TerminalReportEvidence {
        source,
        last_completed,
        detection,
        diagnostics,
        diagnostic_summary,
        optional_dependency_evidence,
        loss_evidence,
        source_scope_record,
    } = report;
    ImportFailure::from_parts(ImportFailureParts {
        cause,
        terminal_control_cause,
        source,
        selected_format,
        detection,
        diagnostics,
        diagnostic_summary,
        optional_dependency_evidence,
        loss_evidence,
        source_scope_record,
        resource_usage,
        last_completed,
    })
}

struct TerminalFailureCause {
    context: AccountedErrorContext,
    terminal_control_cause: Option<ControlCause>,
}

fn store_cause(cause: crate::store::ImportStoreHostError) -> ImportCause {
    ImportCause::Scope(ScopeAbort::new(cause.into_scope_abort_cause()))
}

fn reserve_retained_bytes(
    exec: &mut ImportRootExecution<'_, '_>,
    dimension: ImportDimension,
    bytes: u64,
) -> Result<ImportStoreReservation, ScopeAbortCause> {
    exec.reserve_retained(dimension, bytes)
        .map_err(|cause| cause.into_scope_abort_cause())
}

#[cfg(test)]
mod retained_output_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::ResourceLimits;
    use crate::outcome::ImportInitializationError;
    use crate::{
        CapabilityStatus, CompiledOptions, Format, FormatCapability, FormatDescriptor,
        FormatEncoding, ImportConfigOverlay, ImportRequest, ImportRequestLayer, NoFormatOptions,
        OptionCompileError, OptionCompileLimits, ParseResult, RegistryBuildLimits,
        RegistryBuildScope, RegistryBuilder, ResourceLimitsOverlay,
    };
    use baozi_io::{
        AssetOpenError, AssetOpenErrorKind, AssetOpenStage, AuthorityDomain, OpenedAsset,
    };
    use baozi_operation::{
        LedgerEvidenceError, LedgerEvidencePurpose, LedgerLimitsError, ProgressDecision,
    };
    use std::error::Error;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    #[cfg(feature = "tracing")]
    use tracing::span::{Attributes, Id, Record};
    #[cfg(feature = "tracing")]
    use tracing::{Event, Metadata, Subscriber};

    #[cfg(feature = "tracing")]
    struct SpanCountingSubscriber {
        span_calls: Arc<AtomicUsize>,
    }

    #[cfg(feature = "tracing")]
    impl Subscriber for SpanCountingSubscriber {
        fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
            true
        }

        fn new_span(&self, _attributes: &Attributes<'_>) -> Id {
            let id = self.span_calls.fetch_add(1, Ordering::SeqCst) + 1;
            Id::from_u64(u64::try_from(id).expect("test span id should fit in u64"))
        }

        fn record(&self, _span: &Id, _values: &Record<'_>) {}

        fn record_follows_from(&self, _span: &Id, _follows: &Id) {}

        fn event(&self, _event: &Event<'_>) {}

        fn enter(&self, _span: &Id) {}

        fn exit(&self, _span: &Id) {}
    }

    struct NeverInvokedImporter;

    impl Format for NeverInvokedImporter {
        type Options = NoFormatOptions;

        fn descriptor(&self) -> FormatDescriptor {
            FormatDescriptor::builder(
                FormatId::new("dev.baozi.test.initialization").expect("valid test format id"),
                "Initialization Test",
            )
            .extensions(["init"])
            .encoding(FormatEncoding::Binary)
            .capabilities([(FormatCapability::Geometry, CapabilityStatus::Supported)])
            .build()
            .expect("valid test descriptor")
        }

        fn compile_defaults(
            &self,
            scope: &mut RegistryBuildScope<'_>,
        ) -> Result<CompiledOptions<Self::Options>, OptionCompileError> {
            NoFormatOptions::compile_defaults(scope)
        }

        fn parse(
            &self,
            _options: &Self::Options,
            _context: &mut ParseContext<'_, '_>,
        ) -> ParseResult<()> {
            panic!("ledger initialization failure must not invoke the importer")
        }
    }

    struct InitializationSpyIo {
        domain: AuthorityDomain,
        authority_calls: Arc<AtomicUsize>,
        open_calls: Arc<AtomicUsize>,
    }

    impl AssetIo for InitializationSpyIo {
        fn authority_domain(&self) -> AuthorityDomain {
            self.authority_calls.fetch_add(1, Ordering::SeqCst);
            self.domain.clone()
        }

        fn open(&self, _path: &AssetPath) -> Result<OpenedAsset, AssetOpenError> {
            self.open_calls.fetch_add(1, Ordering::SeqCst);
            Err(AssetOpenError::new(
                AssetOpenStage::Open,
                AssetOpenErrorKind::NotFound,
            ))
        }
    }

    fn initialization_test_request() -> ImportPlan {
        initialization_test_request_with_limits(ResourceLimits::default())
    }

    fn initialization_test_request_with_limits(limits: ResourceLimits) -> ImportPlan {
        let mut registry = RegistryBuilder::new();
        registry
            .register(NeverInvokedImporter)
            .expect("test importer registration");
        registry
            .freeze(RegistryBuildLimits::default())
            .expect("test registry freeze")
            .plan(
                &ImportRequest::from_layers(
                    ImportRequestLayer::default(),
                    ImportRequestLayer::new(
                        ImportConfigOverlay::default()
                            .with_resource_limits(ResourceLimitsOverlay::from_limits(limits)),
                    ),
                ),
                OptionCompileLimits::default(),
            )
            .expect("test request compilation")
    }

    #[test]
    #[allow(
        clippy::result_large_err,
        reason = "the unwind boundary exercises the complete by-value import run error"
    )]
    fn ledger_initialization_failure_is_typed_and_has_no_session_or_host_side_effects() {
        let request = initialization_test_request();
        let authority_calls = Arc::new(AtomicUsize::new(0));
        let open_calls = Arc::new(AtomicUsize::new(0));
        let observer_calls = Arc::new(AtomicUsize::new(0));
        let io = InitializationSpyIo {
            domain: AuthorityDomain::new(),
            authority_calls: Arc::clone(&authority_calls),
            open_calls: Arc::clone(&open_calls),
        };
        let observed_calls = Arc::clone(&observer_calls);
        let control = ImportOperationControl::default().with_progress_observer(move |_| {
            observed_calls.fetch_add(1, Ordering::SeqCst);
            ProgressDecision::Continue
        });
        let injected = LedgerEvidenceError::AllocationFailed {
            purpose: LedgerEvidencePurpose::Dimensions,
            requested_bytes: 128,
        };
        let source = AssetPath::new("asset.init").expect("valid test path");

        #[cfg(feature = "tracing")]
        let span_calls = Arc::new(AtomicUsize::new(0));
        #[cfg(feature = "tracing")]
        let outcome = tracing::subscriber::with_default(
            SpanCountingSubscriber {
                span_calls: Arc::clone(&span_calls),
            },
            || {
                catch_unwind(AssertUnwindSafe(|| {
                    run_import_session(
                        &request,
                        source,
                        PrimaryInput::Asset(&io),
                        ResolverBinding::custom(&DenyDependencies),
                        control,
                        Err(ImportInitializationError::LedgerLimits {
                            source: LedgerLimitsError::Evidence { cause: injected },
                        }),
                    )
                }))
            },
        );
        #[cfg(not(feature = "tracing"))]
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            run_import_session(
                &request,
                source,
                PrimaryInput::Asset(&io),
                ResolverBinding::custom(&DenyDependencies),
                control,
                Err(ImportInitializationError::LedgerLimits {
                    source: LedgerLimitsError::Evidence { cause: injected },
                }),
            )
        }));
        let error = outcome
            .expect("ledger initialization failure must not unwind")
            .expect_err("injected ledger initialization must fail");
        let expected = LedgerLimitsError::Evidence { cause: injected };

        assert!(matches!(
            &error,
            ImportRunError::Initialization {
                source: ImportInitializationError::LedgerLimits { source }
            } if source == &expected
        ));
        assert!(error.operation_failure().is_none());
        let initialization_source = Error::source(&error)
            .and_then(|source| source.downcast_ref::<ImportInitializationError>())
            .expect("run error must retain the typed initialization source");
        let limits_source = Error::source(initialization_source)
            .and_then(|source| source.downcast_ref::<LedgerLimitsError<ImportDimension>>())
            .expect("run error must retain the typed limits source");
        assert_eq!(limits_source, &expected);
        assert!(
            Error::source(limits_source)
                .and_then(|source| source.downcast_ref::<LedgerEvidenceError>())
                .is_some_and(|source| {
                    matches!(
                        source,
                        LedgerEvidenceError::AllocationFailed {
                            purpose: LedgerEvidencePurpose::Dimensions,
                            requested_bytes: 128,
                        }
                    )
                })
        );
        assert_eq!(authority_calls.load(Ordering::SeqCst), 0);
        assert_eq!(open_calls.load(Ordering::SeqCst), 0);
        assert_eq!(observer_calls.load(Ordering::SeqCst), 0);
        #[cfg(feature = "tracing")]
        assert_eq!(span_calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn direct_primary_binding_keeps_the_callers_slice_until_session_cleanup() {
        const LIVE_LIMIT: u64 = 1024 * 1024;
        let limits = ResourceLimits {
            max_live_bytes: LIVE_LIMIT,
            ..ResourceLimits::default()
        };
        let request = initialization_test_request_with_limits(limits);
        let mut payload = vec![
            0x5a;
            usize::try_from(LIVE_LIMIT + 1)
                .expect("the test payload length fits usize")
        ];

        let finish = {
            let store = ImportStoreSessionOwner::try_new(
                ImportOperationControl::default(),
                try_import_store_plan(request.limits()).unwrap(),
            )
            .expect("the retained import store must start");
            let mut data = ImportSessionData::new(
                &request,
                AssetPath::new("asset.direct-reservation").expect("valid test path"),
            );
            let (store, snapshot) = {
                let mut session = ImportSession::new(
                    &request,
                    ResolverBinding::custom(&DenyDependencies),
                    &mut data,
                    store,
                );
                let snapshot = session
                    .bind_primary_bytes(&payload)
                    .expect("caller-owned input does not consume the live allocation budget");
                session
                    .store
                    .with_root_execution(|exec| {
                        for dimension in [
                            ImportDimension::PrimaryBytes,
                            ImportDimension::TotalAssetBytes,
                        ] {
                            let evidence = exec.dimension_state(dimension).unwrap();
                            assert_eq!(evidence.attempted(), payload.len() as u64);
                            assert_eq!(evidence.consumed(), payload.len() as u64);
                            assert_eq!(evidence.live_bytes(), 0);
                        }
                        Ok::<(), crate::store::ImportStoreHostError>(())
                    })
                    .unwrap();
                (session.store, snapshot)
            };
            assert!(matches!(snapshot, BoundPrimary::Borrowed(_)));
            assert!(std::ptr::eq(snapshot.bytes(), payload.as_slice()));
            assert_eq!(data.last_completed.phase(), ImportPhase::PrimaryBound);
            drop(data);
            store.into_finish(ImportParserOutcome::Rejected)
        };
        drop(finish);
        payload[0] = 0xa5;
        assert_eq!(payload[0], 0xa5);
    }
}
