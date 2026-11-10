//! Private host operation access for dependencies, evidence and admitted storage.
use super::*;
use crate::ledger::ImportOperationOwner;
use crate::store::{ImportExecutionFailure, ImportStoreVocabulary, project_store_runtime_error};
use baozi_operation::__retained_store_integration::activation::{
    StoreFailureStorage, StoreInvocationError, StoreInvocationServices,
};
type FailureStorage<'b, 'op> =
    StoreFailureStorage<'b, 'op, ImportOperationOwner, ImportProgressPhase, ImportProgressUnit>;

pub(super) struct ParseViews<'borrow, 'session> {
    pub(super) entry: &'borrow RegistryEntry,
    pub(super) source: &'session AssetPath,
    pub(super) bytes: &'session [u8],
    pub(super) limits: &'session ResourceLimits,
    pub(super) issuer: &'session DependencyOriginIssuer,
    pub(super) terminal: &'session RefCell<Option<ScopeAbortCause>>,
    pub(super) callback_active: &'borrow Cell<bool>,
    pub(super) failure_storage: &'session RefCell<FailureEvidenceStorage>,
    pub(super) primary_io: &'session dyn AssetIo,
    pub(super) primary_authority: &'session AuthorityDomain,
    pub(super) conformance_policy: ConformancePolicy,
    pub(super) loss_policy: LossPolicy,
    pub(super) diagnostics: &'session RefCell<DiagnosticSink>,
    pub(super) loss_evidence: &'session RefCell<AccountedVec<ImportLossEvidence>>,
    pub(super) source_scope_record: &'session RefCell<Option<LiveSourceScopeRecord>>,
}
impl<'session> ParseViews<'_, 'session> {
    fn abort(&self, cause: ScopeAbortCause) -> ParseFailure {
        latch_abort(self.terminal, cause)
    }
    fn preflight(&self) -> ParseResult<()> {
        if self.callback_active.get() {
            return Err(self.abort(ScopeAbortCause::DescriptorContract {
                code: "parse-capability-reentered",
            }));
        }
        preflight_terminal(self.terminal)
    }
    fn runtime(
        &self,
        vocabulary: &ImportStoreVocabulary,
        cause: StoreInvocationError,
    ) -> ParseFailure {
        self.abort(project_store_runtime_error(vocabulary, cause).into_scope_abort_cause())
    }
}

pub(crate) struct ParseOperation<'borrow, 'op, 'session> {
    pub(super) store: crate::store::ImportRootExecution<'borrow, 'op>,
    vocabulary: &'borrow ImportStoreVocabulary,
    pub(super) views: ParseViews<'borrow, 'session>,
    pub(super) resolver: ResolverBinding<'session>,
    pub(super) resource_graph: &'session RefCell<ResourceGraph>,
    pub(super) optional_dependency_evidence:
        &'session RefCell<AccountedVec<OptionalDependencyEvidence>>,
    pub(super) dependency_failure: &'borrow RefCell<Option<DependencyResolutionContext>>,
    pub(super) dependency_failure_context: &'borrow RefCell<Option<DependencyFailureContext>>,
}

impl<'borrow, 'op, 'session> ParseServices<'borrow, 'op, 'session> {
    fn bind(
        numeric: StoreInvocationServices<
            'borrow,
            'op,
            ImportOperationOwner,
            ImportProgressPhase,
            ImportProgressUnit,
        >,
        vocabulary: &'borrow ImportStoreVocabulary,
        views: &'borrow ParseViews<'borrow, 'session>,
    ) -> Self {
        Self {
            store: crate::store::ImportStoreServices::new(numeric, vocabulary),
            views,
        }
    }
}

impl<'session, 'inv: 'session> ParseContext<'session, 'inv> {
    pub(super) fn capture_format_failure<P: FormatFailureEvidenceProducer>(
        &mut self,
        producer: P,
    ) -> ParseFailure {
        let mut producer = Some(producer);
        let captured = (|| {
            preflight_terminal(self.terminal)?;
            if self.callback_active.get() {
                return Err(self.descriptor_contract_failure("parse-capability-reentered"));
            }
            let result = self
                .store_owner
                .with_failure_storage(|storage, vocabulary| {
                    capture_format_failure(
                        FormatFailureHost::bind(
                            (storage, vocabulary),
                            &self.entry,
                            self.terminal,
                            &self.callback_active,
                            self.format_failure_storage,
                        ),
                        producer
                            .take()
                            .expect("failure capture executes at most once"),
                    )
                });
            match result {
                Ok(failure) => Ok(failure),
                Err(cause) => Err(self
                    .store_owner
                    .parser_runtime_failure(cause, self.terminal)),
            }
        })();

        if let Some(producer) = producer.take() {
            let _callback = if self.callback_active.replace(true) {
                None
            } else {
                Some(ParseCallbackGuard {
                    active: &self.callback_active,
                })
            };
            if let Err(payload) = catch_unwind(AssertUnwindSafe(|| drop(producer))) {
                discard_untrusted_panic_payload(payload);
                return latch_abort(
                    self.terminal,
                    ScopeAbortCause::TrustedExtension {
                        boundary: TrustedExtensionBoundary::FormatFailureDetail,
                        code: "format-failure-producer-drop-panicked",
                    },
                );
            }
        }
        match captured {
            Ok(failure) | Err(failure) => failure,
        }
    }

    /// Replacement entry: the real registry and the actual session outcome owner close it.
    #[allow(
        clippy::result_large_err,
        reason = "the region preserves owned callback errors and exact inline numeric causes until actual import exit classification"
    )]
    pub(crate) fn with_operation<R, E: From<ParseFailure>>(
        &mut self,
        action: impl for<'op> FnOnce(&mut ParseOperation<'_, 'op, 'session>) -> Result<R, E>,
    ) -> Result<R, E> {
        preflight_terminal(self.terminal).map_err(E::from)?;
        let views = ParseViews {
            entry: &self.entry,
            source: self.primary_source,
            bytes: self.primary_bytes,
            limits: self.limits,
            issuer: self.dependency_origin_issuer,
            terminal: self.terminal,
            callback_active: &self.callback_active,
            failure_storage: self.format_failure_storage,
            primary_io: self.primary_io,
            primary_authority: self.primary_authority,
            conformance_policy: self.conformance_policy,
            loss_policy: self.loss_policy,
            diagnostics: self.diagnostics,
            loss_evidence: self.loss_evidence,
            source_scope_record: self.source_scope_record,
        };
        let result = self
            .store_owner
            .with_service_execution(|numeric, vocabulary| {
                let mut root = ParseOperation {
                    store: crate::store::ImportRootExecution::new(numeric, vocabulary),
                    vocabulary,
                    views,
                    resolver: self.resolver,
                    resource_graph: self.resource_graph,
                    optional_dependency_evidence: self.optional_dependency_evidence,
                    dependency_failure: &self.dependency_failure,
                    dependency_failure_context: &self.dependency_failure_context,
                };
                let result = action(&mut root);
                result.map_err(ImportExecutionFailure::Owned)
            });
        match result {
            Ok(value) => Ok(value),
            Err(ImportExecutionFailure::Owned(cause)) => Err(cause),
            Err(ImportExecutionFailure::Runtime(cause)) => {
                // All start/close runtime diagnostics use the real vocabulary after the borrow.
                Err(E::from(
                    self.store_owner
                        .parser_runtime_failure(cause, self.terminal),
                ))
            }
        }
    }
}

impl<'op, 'session> ParseOperation<'_, 'op, 'session> {
    pub(crate) fn services(&mut self) -> ParseResult<ParseServices<'_, 'op, 'session>> {
        self.views.preflight()?;
        Ok(ParseServices::bind(
            self.store.raw.services(),
            self.vocabulary,
            &self.views,
        ))
    }
    #[cfg(test)]
    pub(super) fn storage(&mut self) -> ParseResult<ParseStorage<'_, 'op, 'session>> {
        self.views.preflight()?;
        Ok(ParseStorage::new(
            crate::store::ImportOrdinaryStorage::new(
                self.store.raw.ordinary_storage(),
                self.vocabulary,
            ),
            StorageIdentity {
                issuer: self.views.issuer,
                terminal: self.views.terminal,
            },
            self.views.callback_active,
        ))
    }
    pub(super) fn allocation_failure(&self, resource: &'static str) -> ParseFailure {
        if let Err(cause) = self.views.preflight() {
            return cause;
        }
        self.views.abort(ScopeAbortCause::Allocation { resource })
    }
    pub(super) fn poll(&mut self) -> ParseResult<()> {
        self.views.preflight()?;
        self.store
            .raw
            .checkpoint()
            .map_err(|cause| self.views.runtime(self.vocabulary, cause))
    }
}

pub(super) struct FormatFailureHost<'b, 'op> {
    storage: FailureStorage<'b, 'op>,
    vocabulary: &'b ImportStoreVocabulary,
    entry: &'b RegistryEntry,
    terminal: &'b RefCell<Option<ScopeAbortCause>>,
    callback_active: &'b Cell<bool>,
    format_failure_storage: &'b RefCell<FailureEvidenceStorage>,
}
impl<'b, 'op> FormatFailureHost<'b, 'op> {
    pub(crate) fn bind(
        (storage, vocabulary): (FailureStorage<'b, 'op>, &'b ImportStoreVocabulary),
        entry: &'b RegistryEntry,
        terminal: &'b RefCell<Option<ScopeAbortCause>>,
        callback_active: &'b Cell<bool>,
        format_failure_storage: &'b RefCell<FailureEvidenceStorage>,
    ) -> Self {
        Self {
            storage,
            vocabulary,
            entry,
            terminal,
            callback_active,
            format_failure_storage,
        }
    }
    fn abort(&self, cause: ScopeAbortCause) -> ParseFailure {
        latch_abort(self.terminal, cause)
    }
    fn reentrant_capability_failure(&self) -> ParseFailure {
        self.abort(ScopeAbortCause::DescriptorContract {
            code: "parse-capability-reentered",
        })
    }
    fn preflight_active(&self) -> ParseResult<()> {
        if self.callback_active.get() {
            return Err(self.reentrant_capability_failure());
        }
        preflight_terminal(self.terminal)
    }
    fn enter_parse_callback(&self) -> ParseResult<ParseCallbackGuard<'b>> {
        if self.callback_active.replace(true) {
            return Err(self.reentrant_capability_failure());
        }
        Ok(ParseCallbackGuard {
            active: self.callback_active,
        })
    }
    fn capacity_plan_error(
        &self,
        resource: &'static str,
        cause: CapacityPlanError,
    ) -> ParseFailure {
        if let Err(failure) = self.preflight_active() {
            return failure;
        }
        match cause {
            CapacityPlanError::CapacityOverflow | CapacityPlanError::AllocationTooLarge { .. } => {
                self.abort(ScopeAbortCause::ResourceLimit {
                    resource,
                    limit: u64::MAX,
                })
            }
            CapacityPlanError::InvalidState { .. } | CapacityPlanError::StalePlan { .. } => self
                .abort(ScopeAbortCause::DescriptorContract {
                    code: "capacity-plan-contract-failed",
                }),
            cause @ CapacityPlanError::CapacityEnvelopeViolated { .. } => {
                self.abort(ScopeAbortCause::CapacityEnvelope { resource, cause })
            }
            _ => self.abort(ScopeAbortCause::DescriptorContract {
                code: "capacity-plan-error-unknown",
            }),
        }
    }
    fn reserve_retained_storage_cause(
        &mut self,
        class: ImportStorageClass,
        bytes: u64,
        allocations: u64,
    ) -> Result<ImportStoreReservation, ScopeAbortCause> {
        let (phase, dimension) = class.accounting();
        ImportStoreReservation::reserve_failure_storage(
            &mut self.storage,
            self.vocabulary.phase(phase),
            self.vocabulary.dimension(dimension),
            bytes,
            allocations,
        )
        .map_err(|cause| {
            project_store_runtime_error(self.vocabulary, cause).into_scope_abort_cause()
        })
    }
    fn resize_live(
        &mut self,
        reservation: &mut ImportLiveReservation<'_>,
        bytes: u64,
    ) -> ParseResult<()> {
        self.preflight_active()?;
        let result = reservation
            .reservation
            .resize_failure_storage(&self.storage, bytes)
            .map_err(|cause| {
                project_store_runtime_error(self.vocabulary, cause).into_scope_abort_cause()
            });
        result.map_err(|cause| self.abort(cause))?;
        Ok(())
    }
}

pub(super) fn capture_format_failure<P: FormatFailureEvidenceProducer>(
    mut host: FormatFailureHost<'_, '_>,
    producer: P,
) -> ParseFailure {
    let format_failure_storage = host.format_failure_storage;

    let mut producer = Some(producer);
    let captured = (|| -> ParseResult<(FormatFailureEnvelope, FormatFailureEvidence)> {
        host.preflight_active()?;
        let failure_storage_is_active = match format_failure_storage.try_borrow() {
            Ok(storage) => storage.is_active(),
            Err(_) => return Err(host.reentrant_capability_failure()),
        };
        if failure_storage_is_active {
            return Err(host.abort(ScopeAbortCause::DescriptorContract {
                code: "format-failure-storage-already-active",
            }));
        }
        let capacity_plan = BoundedFormatFailureDetailSink::capacity_plan()
            .map_err(|cause| host.capacity_plan_error("format-failure-evidence-storage", cause))?;
        let envelope_bytes = capacity_plan
            .envelope_bytes()
            .map_err(|cause| host.capacity_plan_error("format-failure-evidence-storage", cause))?;
        let mut storage = ImportLiveReservation {
            reservation: host
                .reserve_retained_storage_cause(
                    ImportStorageClass::FormatNormalization,
                    envelope_bytes,
                    3,
                )
                .map_err(|cause| host.abort(cause))?,
            scope: PhantomData,
        };
        let allocation_error = |cause| match cause {
            FormatFailureDetailCause::CapacityPlan(cause) => {
                host.capacity_plan_error("format-failure-evidence-storage", cause)
            }
            cause => host.abort(ScopeAbortCause::FormatFailureDetail(cause)),
        };
        let (envelope, owner_storage_bytes) =
            FormatFailureEnvelope::try_allocate(host.entry.descriptor_handle(), capacity_plan)
                .map_err(allocation_error)?;
        let (mut evidence, actual_storage_bytes) =
            BoundedFormatFailureDetailSink::try_allocate(capacity_plan)
                .map_err(allocation_error)?;
        let actual_storage_bytes = actual_storage_bytes
            .checked_add(owner_storage_bytes)
            .ok_or_else(|| {
                host.capacity_plan_error(
                    "format-failure-evidence-storage",
                    CapacityPlanError::CapacityOverflow,
                )
            })?;
        host.resize_live(&mut storage, actual_storage_bytes)?;
        {
            let mut failure_storage = match format_failure_storage.try_borrow_mut() {
                Ok(storage) => storage,
                Err(_) => return Err(host.reentrant_capability_failure()),
            };
            if failure_storage.is_active() {
                return Err(host.abort(ScopeAbortCause::DescriptorContract {
                    code: "format-failure-storage-already-active",
                }));
            }
            failure_storage.reservation = Some(storage.into_reservation());
            failure_storage.format_captured = true;
        }

        let Some(producer) = producer.as_ref() else {
            return Err(host.abort(ScopeAbortCause::DescriptorContract {
                code: "format-failure-producer-was-lost",
            }));
        };
        let code_result = {
            let _callback = host.enter_parse_callback()?;
            catch_unwind(AssertUnwindSafe(|| producer.code()))
        };
        let code = match code_result {
            Ok(code) => code,
            Err(payload) => {
                discard_untrusted_panic_payload(payload);
                return Err(host.abort(ScopeAbortCause::TrustedExtension {
                    boundary: TrustedExtensionBoundary::FormatFailureDetail,
                    code: "format-failure-code-panicked",
                }));
            }
        };
        host.preflight_active()?;
        if !valid_diagnostic_code(code) {
            return Err(host.abort(ScopeAbortCause::DescriptorContract {
                code: "invalid-format-failure-code",
            }));
        }
        evidence
            .store_code(code)
            .map_err(|cause| host.abort(ScopeAbortCause::FormatFailureDetail(cause)))?;
        let details_result = {
            let _callback = host.enter_parse_callback()?;
            catch_unwind(AssertUnwindSafe(|| {
                producer.visit_details(&mut evidence);
            }))
        };
        if let Err(payload) = details_result {
            discard_untrusted_panic_payload(payload);
            return Err(host.abort(ScopeAbortCause::TrustedExtension {
                boundary: TrustedExtensionBoundary::FormatFailureDetail,
                code: "format-failure-detail-panicked",
            }));
        }
        host.preflight_active()?;
        evidence
            .finish()
            .map(|evidence| (envelope, evidence))
            .map_err(|cause| host.abort(ScopeAbortCause::FormatFailureDetail(cause)))
    })();

    let producer_drop = match host.enter_parse_callback() {
        Ok(_callback) => catch_unwind(AssertUnwindSafe(|| drop(producer.take()))),
        Err(failure) => {
            if let Err(payload) = catch_unwind(AssertUnwindSafe(|| drop(producer.take()))) {
                discard_untrusted_panic_payload(payload);
            }
            return failure;
        }
    };
    if let Err(payload) = producer_drop {
        discard_untrusted_panic_payload(payload);
        return host.abort(ScopeAbortCause::TrustedExtension {
            boundary: TrustedExtensionBoundary::FormatFailureDetail,
            code: "format-failure-producer-drop-panicked",
        });
    }

    match captured {
        Ok((envelope, evidence)) => match host.preflight_active() {
            Ok(()) => {
                let storage = format_failure_storage.borrow_mut().reservation.take();
                if storage.is_none() {
                    return host.abort(ScopeAbortCause::DescriptorContract {
                        code: "format-failure-without-storage-reservation",
                    });
                }
                ParseFailure::format(envelope.seal(evidence, storage))
            }
            Err(failure) => failure,
        },
        Err(failure) => failure,
    }
}
