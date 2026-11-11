//! Typed output execution and terminal authority over the original numeric roots.

use super::*;
use crate::retained::FiniteRetainedOutputPayload;
use crate::retained::PublishedOutcomeEvidenceOutput;
use crate::retained::StoreOutputLineage;
use crate::retained::{RetainedTypedOutputClosure, RetainedTypedOutputFreezeDecision};
use std::convert::Infallible;

/// Lineage of a terminal-only operation after its body and source loans have ended.
/// The original numeric invocation retains the exact source identity.
pub struct TerminalStoreLineage {
    _private: (),
}

impl TerminalStoreLineage {
    pub(super) const fn new() -> Self {
        Self { _private: () }
    }
}

/// Concrete numerical roles. The domain retains its own closed tables and validation result.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreExecutionPolicy<P, D> {
    pub phase: P,
    pub work_dimension: D,
    pub scratch_dimension: D,
    pub retained_dimension: D,
    pub semantic_bytes_dimension: Option<D>,
}

/// Additional publication roles retained by the finite edit protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreOutputPolicy {
    pub phase: StorePhaseKey,
    pub work_dimension: StoreDimensionKey,
    pub scratch_dimension: StoreDimensionKey,
    pub retained_dimension: StoreDimensionKey,
    pub output_dimension: StoreDimensionKey,
    pub evidence_dimension: StoreDimensionKey,
    pub semantic_bytes_dimension: Option<StoreDimensionKey>,
}

impl StoreOutputPolicy {
    pub const fn execution(self) -> StoreExecutionPolicy<StorePhaseKey, StoreDimensionKey> {
        StoreExecutionPolicy {
            phase: self.phase,
            work_dimension: self.work_dimension,
            scratch_dimension: self.scratch_dimension,
            retained_dimension: self.retained_dimension,
            semantic_bytes_dimension: self.semantic_bytes_dimension,
        }
    }

    pub(in crate::concrete_store) fn validate(
        self,
        domain: &StoreKeyDomain,
    ) -> Result<(), StoreRuntimeError> {
        if !domain.owns_phase(self.phase) {
            return Err(StoreRuntimeError::ForeignPhaseDomain { phase: self.phase });
        }
        for dimension in [
            self.work_dimension,
            self.scratch_dimension,
            self.retained_dimension,
            self.output_dimension,
            self.evidence_dimension,
        ] {
            if !domain.owns_dimension(dimension) {
                return Err(StoreRuntimeError::ForeignDimensionDomain { dimension });
            }
        }
        if let Some(dimension) = self.semantic_bytes_dimension
            && !domain.owns_dimension(dimension)
        {
            return Err(StoreRuntimeError::ForeignDimensionDomain { dimension });
        }
        Ok(())
    }

    fn plan(self, evidence: Option<RetainedStoreBlockTablePlan>) -> RetainedStorePublicationPlan {
        RetainedStorePublicationPlan::typed_output(self, evidence)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreOutputStorageBuildError<R: Copy, P = StorePhaseKey, D = StoreDimensionKey> {
    Runtime(StoreRuntimeError<P, D>),
    Rejected(R),
}
impl<R: Copy, P, D> From<StoreRuntimeError<P, D>> for StoreOutputStorageBuildError<R, P, D> {
    fn from(cause: StoreRuntimeError<P, D>) -> Self {
        Self::Runtime(cause)
    }
}
impl<R: Copy, P, D> From<StoreWorkError<P, D>> for StoreOutputStorageBuildError<R, P, D> {
    fn from(cause: StoreWorkError<P, D>) -> Self {
        Self::Runtime(cause.into())
    }
}
impl<P, D> StoreOutputStorageBuildError<Infallible, P, D> {
    pub fn into_runtime(self) -> StoreRuntimeError<P, D> {
        match self {
            Self::Runtime(cause) => cause,
            Self::Rejected(cause) => match cause {},
        }
    }
}

/// Binds a core-owned candidate to its original numeric invocation and immutable account.
#[derive(Debug)]
pub struct StoreOutputOrigin {
    pub(in crate::concrete_store) identity: crate::ledger::LedgerIdentity,
}

/// Exact evidence membership established by visiting the actual retained graph.
pub struct StoreOutputEvidenceSeal {
    closure: RetainedTypedOutputClosure,
}

/// Exact numerical evidence closure and its typed root, bound before final control.
pub struct TypedStoreOutputEvidenceSeal<Kind, Tag> {
    closure: RetainedTypedOutputClosure,
    root: OutcomeEvidenceStoreRef<Kind, Tag>,
}

/// Committed real evidence, independent of the Scene's typed ownership.
pub struct StoreOutputEvidence {
    raw: PublishedOutcomeEvidenceOutput<StoredBlock>,
}
impl StoreOutputEvidence {
    pub fn into_store<Kind, Tag: 'static>(
        self,
        root: OutcomeEvidenceStoreRef<Kind, Tag>,
    ) -> Result<PublishedOutcomeEvidenceStore<Kind, Tag>, Self> {
        if !self.raw.identifies_root(root.raw.identity()) {
            return Err(self);
        }
        Ok(PublishedOutcomeEvidenceStore {
            raw: self.raw,
            root,
        })
    }
}

pub struct StoreOutputPublication {
    pub lineage: StoreOutputLineage,
    pub outcome_evidence: Option<StoreOutputEvidence>,
    pub ledger_evidence: StoreLedgerEvidence,
}
pub struct FiniteStoreOutputPublication {
    pub lineage: StoreOutputLineage,
    pub outcome_evidence: Option<StoreOutputEvidence>,
    pub facts: FiniteStoreFacts,
}

/// No output/proof generic or payload slots are involved in this publication authority.
pub struct StoreOutputAssembly<'inv, O: OperationOwner, PP: ProgressPhase, U: ProgressUnit> {
    inner: RetainedStorePublicationAssembly<'inv, O, PP, U, TerminalStoreLineage>,
    policy: StoreOutputPolicy,
}
#[derive(Debug)]
pub enum StoreOutputOpenFailure {
    Open(StoreRuntimeError),
    Prepare(StorePrepareError),
}

pub struct StoreOutputOpenError<'inv, O: OperationOwner, PP: ProgressPhase, U: ProgressUnit> {
    inner: RetainedStoreOpenError<'inv, O, PP, U, TerminalStoreLineage>,
}
impl<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit> StoreOutputOpenError<'_, O, PP, U> {
    pub fn cause(&self) -> &StoreRuntimeError {
        self.inner.cause()
    }
    pub fn reject(self, code: u32) -> Result<PreparedStoreFallback, StoreOutputOpenFailure> {
        match self.inner.into_disposition() {
            Ok(recovery) => recovery
                .prepare_minimal_fallback_with(|_| code)
                .map_err(StoreOutputOpenFailure::Prepare),
            Err(cause) => Err(StoreOutputOpenFailure::Open(cause)),
        }
    }
}

/// Rejected final control/destination retains the same original fallback authority.
pub struct StoreOutputRejection<'inv, O: OperationOwner, PP: ProgressPhase, U: ProgressUnit> {
    assembly: StoreOutputAssembly<'inv, O, PP, U>,
    cause: StoreRuntimeError,
}
impl<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit> StoreOutputRejection<'_, O, PP, U> {
    pub fn cause(&self) -> &StoreRuntimeError {
        &self.cause
    }
    pub fn reject(self, code: u32) -> Result<PreparedStoreFallback, StorePrepareError> {
        let inner = self.assembly.inner;
        let RetainedStorePublicationAssembly { raw, domain, .. } = inner;
        raw.finish_typed_output_fallback(PreparationFailureCode::domain(code))
            .map(|raw| classify_prepared_fallback(raw, domain.into_owned()))
            .map_err(StorePrepareError::from_raw)
    }
}

pub struct StoreOutputFinalizationPermit<
    'inv,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
> {
    assembly: StoreOutputAssembly<'inv, O, PP, U>,
    closure: RetainedTypedOutputClosure,
}

impl<
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
> DirectStoreOperation<O, PP, U, P, D>
{
    pub fn with_output_execution<R, E: From<StoreRuntimeError<P, D>>>(
        &mut self,
        body: impl for<'op> FnOnce(&mut StoreOutputExecution<'op, O, PP, U, P, D>) -> Result<R, E>,
    ) -> Result<R, E> {
        let origin = StoreOutputOrigin {
            identity: self.raw.as_ref().expect("live direct operation").identity(),
        };
        let parts = self
            .raw
            .as_mut()
            .expect("live direct operation")
            .exclusive_parts()
            .map_err(execution::map_execution_error)?;
        execution::execute_store_output_parts(parts, self.policy, None, origin, body)
    }
}

impl<'inv, O: OperationOwner, PP: ProgressPhase, U: ProgressUnit, L>
    RetainedStoreOperation<'inv, O, PP, U, L>
{
    pub fn with_output_execution<R, E: From<StoreRuntimeError>>(
        &mut self,
        policy: StoreOutputPolicy,
        source: Option<&StoreOutputLineage>,
        body: impl for<'op> FnOnce(&mut StoreOutputExecution<'op, O, PP, U>) -> Result<R, E>,
    ) -> Result<R, E> {
        policy.validate(&self.domain)?;
        if let Some(source) = source {
            self.raw
                .loan_mut()
                .bind_output_source(source)
                .map_err(|cause| map_writer_error(&cause))?;
        }
        let origin = StoreOutputOrigin {
            identity: self.raw.loan().output_identity(),
        };
        let parts = self
            .raw
            .loan_mut()
            .exclusive_parts()
            .map_err(execution::map_execution_error)?;
        execution::execute_store_output_parts(parts, policy.execution(), source, origin, body)
    }

    pub fn try_output_assembly(
        self,
        policy: StoreOutputPolicy,
        evidence: Option<RetainedStoreBlockTablePlan>,
    ) -> Result<StoreOutputAssembly<'inv, O, PP, U>, StoreOutputOpenError<'inv, O, PP, U>> {
        let Self {
            raw,
            domain,
            lineage,
        } = self;
        drop(lineage);
        let operation = RetainedStoreOperation {
            raw,
            domain,
            lineage: TerminalStoreLineage::new(),
        };
        operation
            .try_publication_assembly(policy.plan(evidence))
            .map(|inner| StoreOutputAssembly { inner, policy })
            .map_err(|inner| StoreOutputOpenError { inner })
    }
}

impl<'inv, O: OperationOwner, PP: ProgressPhase, U: ProgressUnit>
    StoreOutputAssembly<'inv, O, PP, U>
{
    pub fn reject(self, code: u32) -> Result<PreparedStoreFallback, StorePrepareError> {
        StoreOutputRejection {
            assembly: self,
            cause: StoreRuntimeError::SuccessOutcomeRejected,
        }
        .reject(code)
    }

    pub fn ordinary(&mut self) -> StorePublicationLoan<'_, O, PP, U, TerminalStoreLineage> {
        self.inner.ordinary()
    }

    pub fn with_output_execution<R, E: From<StoreRuntimeError>>(
        &mut self,
        policy: StoreOutputPolicy,
        source: Option<&StoreOutputLineage>,
        body: impl for<'op> FnOnce(&mut StoreOutputExecution<'op, O, PP, U>) -> Result<R, E>,
    ) -> Result<R, E> {
        policy.validate(&self.inner.domain)?;
        let op = self
            .inner
            .raw
            .loan_mut()
            .typed_output_operation()
            .map_err(|cause| map_publication_error(&cause))?;
        if let Some(source) = source {
            op.bind_output_source(source)
                .map_err(|cause| map_writer_error(&cause))?;
        }
        let origin = StoreOutputOrigin {
            identity: op.output_identity(),
        };
        let parts = op
            .exclusive_parts()
            .map_err(execution::map_execution_error)?;
        execution::execute_store_output_parts(parts, policy.execution(), source, origin, body)
    }

    pub fn validate_evidence<Kind, Tag>(
        &mut self,
        root: OutcomeEvidenceStoreRef<Kind, Tag>,
        validate: impl for<'a, 'b> FnOnce(
            &mut StoreEvidenceValidationSession<'a, 'b>,
            OutcomeEvidenceStoreRef<Kind, Tag>,
        ) -> bool,
    ) -> Result<StoreOutputEvidenceSeal, StoreRuntimeError>
    where
        Tag: Copy + Send + Sync + 'static,
    {
        self.inner
            .raw
            .loan_mut()
            .qualify_typed_output_evidence(root.raw, |raw, _| {
                validate(&mut StoreEvidenceValidationSession { raw }, root)
            })
            .map(|closure| StoreOutputEvidenceSeal { closure })
            .map_err(|cause| map_publication_error(&cause))
    }

    pub fn issue_finalization(
        mut self,
        origin: StoreOutputOrigin,
        evidence: Option<StoreOutputEvidenceSeal>,
        progress: FinalProgress<PP, U>,
    ) -> Result<StoreOutputFinalizationPermit<'inv, O, PP, U>, StoreOutputRejection<'inv, O, PP, U>>
    {
        if !self
            .inner
            .raw
            .loan()
            .matches_output_identity(origin.identity)
        {
            return Err(StoreOutputRejection {
                assembly: self,
                cause: StoreRuntimeError::InvalidSourceSlot,
            });
        }
        let closure = match evidence {
            Some(seal) => Ok(seal.closure),
            None => self
                .inner
                .raw
                .loan_mut()
                .qualify_typed_output_without_evidence(),
        };
        let closure = match closure {
            Ok(closure) => closure,
            Err(cause) => {
                return Err(StoreOutputRejection {
                    assembly: self,
                    cause: map_publication_error(&cause),
                });
            }
        };
        let decision = self.inner.raw.loan_mut().issue_typed_output_freeze(
            &closure,
            self.policy.output_dimension,
            self.policy.evidence_dimension,
            progress,
        );
        match decision {
            Ok(RetainedTypedOutputFreezeDecision::Ready) => Ok(StoreOutputFinalizationPermit {
                assembly: self,
                closure,
            }),
            Ok(RetainedTypedOutputFreezeDecision::Interrupted { control_cause }) => {
                Err(StoreOutputRejection {
                    assembly: self,
                    cause: control_cause.map_or(
                        StoreRuntimeError::SuccessOutcomeRejected,
                        StoreRuntimeError::Control,
                    ),
                })
            }
            Ok(RetainedTypedOutputFreezeDecision::DestinationRejected { cause }) => {
                Err(StoreOutputRejection {
                    assembly: self,
                    cause: map_writer_error(&cause),
                })
            }
            Err(_) => Err(StoreOutputRejection {
                assembly: self,
                cause: StoreRuntimeError::OwnershipUnverified,
            }),
        }
    }
}

impl<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit>
    StoreOutputFinalizationPermit<'_, O, PP, U>
{
    pub fn contain(self) -> StorePrepareError {
        StorePrepareError::FinalizationContainment(
            self.assembly.inner.raw.contain_activation_fault(),
        )
    }
    pub fn reject(self, code: u32) -> Result<PreparedStoreFallback, StorePrepareError> {
        StoreOutputRejection {
            assembly: self.assembly,
            cause: StoreRuntimeError::SuccessOutcomeRejected,
        }
        .reject(code)
    }
    pub fn commit(self) -> Result<StoreOutputPublication, StorePrepareError> {
        let RetainedStorePublicationAssembly { raw, domain, .. } = self.assembly.inner;
        let raw = raw
            .finish_typed_output(self.closure)
            .map_err(StorePrepareError::from_raw)?;
        let domain = domain.into_owned();
        let raw = raw.into_typed_output();
        Ok(StoreOutputPublication {
            lineage: raw.lineage,
            outcome_evidence: raw.outcome_evidence.map(|raw| StoreOutputEvidence { raw }),
            ledger_evidence: StoreLedgerEvidence::from_raw(raw.ledger_evidence, domain),
        })
    }
}

pub struct FiniteStoreOutputAssembly<'inv, O: OperationOwner, PP: ProgressPhase, U: ProgressUnit> {
    fields: finite::FiniteStoreFinalFields<'inv, O, PP, U>,
    state: StorePublicationState,
    policy: StoreOutputPolicy,
}
pub struct FiniteStoreOutputFinalizationPermit<
    'inv,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
> {
    assembly: FiniteStoreOutputAssembly<'inv, O, PP, U>,
    closure: RetainedTypedOutputClosure,
}

/// Original finite publication authority carrying its already validated evidence root.
pub struct FiniteStoreEvidenceOutputPermit<
    'inv,
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    Kind,
    Tag,
> {
    permit: FiniteStoreOutputFinalizationPermit<'inv, O, PP, U>,
    root: OutcomeEvidenceStoreRef<Kind, Tag>,
}

impl<'inv, O: OperationOwner, PP: ProgressPhase, U: ProgressUnit, L>
    FiniteRetainedStoreOperation<'inv, O, PP, U, L>
{
    pub fn with_output_execution<R, E: From<StoreRuntimeError>>(
        &mut self,
        policy: StoreOutputPolicy,
        source: Option<&StoreOutputLineage>,
        body: impl for<'op> FnOnce(&mut StoreOutputExecution<'op, O, PP, U>) -> Result<R, E>,
    ) -> Result<R, E> {
        let domain = self.fields.domain.as_ref().expect("original finite domain");
        policy.validate(domain)?;
        let mut loan = self
            .fields
            .raw
            .loan()
            .ok_or(StoreRuntimeError::FallbackOnly)?;
        if let Some(source) = source {
            loan.bind_output_source(source)
                .map_err(|cause| map_writer_error(&cause))?;
        }
        let origin = StoreOutputOrigin {
            identity: loan.output_identity(),
        };
        let parts = loan
            .exclusive_parts()
            .map_err(execution::map_execution_error)?;
        execution::execute_store_output_parts(parts, policy.execution(), source, origin, body)
    }

    pub fn try_output_assembly(
        self,
        policy: StoreOutputPolicy,
        evidence: Option<RetainedStoreBlockTablePlan>,
    ) -> Result<FiniteStoreOutputAssembly<'inv, O, PP, U>, FiniteStoreExitError<O, PP, U>> {
        let assembly = self.try_publication_assembly(policy.plan(evidence))?;
        let transition = finite::FinitePublicationTransition::from_assembly(assembly);
        let (fields, state, error) = transition.finish();
        if let Some(error) = error {
            return Err(fields.into_request_error(Some(error)));
        }
        Ok(FiniteStoreOutputAssembly {
            fields,
            state,
            policy,
        })
    }
}

impl<'inv, O: OperationOwner, PP: ProgressPhase, U: ProgressUnit>
    FiniteStoreOutputAssembly<'inv, O, PP, U>
{
    pub fn reject(
        self,
        code: u32,
    ) -> Result<PreparedFiniteStoreFallback, FiniteStoreExitError<O, PP, U>> {
        self.fields.prepare_typed_output_fallback(code)
    }

    pub fn ordinary(&mut self) -> StorePublicationLoan<'_, O, PP, U, TerminalStoreLineage> {
        StorePublicationLoan {
            raw: crate::retained::RetainedPublicationAssemblyBorrow::from_loan(
                self.fields
                    .raw
                    .assembly_loan()
                    .expect("original typed finite assembly"),
            ),
            domain: self.fields.domain.as_ref().expect("original finite domain"),
            state: &mut self.state,
            lineage: PhantomData,
        }
    }

    pub fn with_output_execution<R, E: From<StoreRuntimeError>>(
        &mut self,
        policy: StoreOutputPolicy,
        source: Option<&StoreOutputLineage>,
        body: impl for<'op> FnOnce(&mut StoreOutputExecution<'op, O, PP, U>) -> Result<R, E>,
    ) -> Result<R, E> {
        let domain = self.fields.domain.as_ref().expect("original finite domain");
        policy.validate(domain)?;
        let mut assembly = crate::retained::RetainedPublicationAssemblyBorrow::from_loan(
            self.fields
                .raw
                .assembly_loan()
                .ok_or(StoreRuntimeError::FallbackOnly)?,
        );
        let op = assembly
            .loan_mut()
            .typed_output_operation()
            .map_err(|cause| map_publication_error(&cause))?;
        if let Some(source) = source {
            op.bind_output_source(source)
                .map_err(|cause| map_writer_error(&cause))?;
        }
        let origin = StoreOutputOrigin {
            identity: op.output_identity(),
        };
        let parts = op
            .exclusive_parts()
            .map_err(execution::map_execution_error)?;
        execution::execute_store_output_parts(parts, policy.execution(), source, origin, body)
    }

    pub fn validate_typed_evidence<Kind, Tag>(
        &mut self,
        root: OutcomeEvidenceStoreRef<Kind, Tag>,
        validate: impl for<'a, 'b> FnOnce(
            &mut StoreEvidenceValidationSession<'a, 'b>,
            OutcomeEvidenceStoreRef<Kind, Tag>,
        ) -> bool,
    ) -> Result<TypedStoreOutputEvidenceSeal<Kind, Tag>, StoreRuntimeError>
    where
        Tag: Copy + Send + Sync + 'static,
    {
        self.fields
            .assembly_borrow()
            .loan_mut()
            .qualify_typed_output_evidence(root.raw, |raw, _| {
                validate(&mut StoreEvidenceValidationSession { raw }, root)
            })
            .map(|closure| TypedStoreOutputEvidenceSeal { closure, root })
            .map_err(|cause| map_publication_error(&cause))
    }

    #[expect(
        clippy::type_complexity,
        reason = "the typed numerical root and original finite error retain their exact types"
    )]
    pub fn issue_finalization_with_evidence<Kind, Tag>(
        self,
        origin: StoreOutputOrigin,
        evidence: TypedStoreOutputEvidenceSeal<Kind, Tag>,
        progress: FinalProgress<PP, U>,
    ) -> Result<
        FiniteStoreEvidenceOutputPermit<'inv, O, PP, U, Kind, Tag>,
        FiniteStoreExitError<O, PP, U>,
    > {
        let TypedStoreOutputEvidenceSeal { closure, root } = evidence;
        self.issue_finalization(origin, Some(StoreOutputEvidenceSeal { closure }), progress)
            .map(|permit| FiniteStoreEvidenceOutputPermit { permit, root })
    }

    pub fn issue_finalization(
        mut self,
        origin: StoreOutputOrigin,
        evidence: Option<StoreOutputEvidenceSeal>,
        progress: FinalProgress<PP, U>,
    ) -> Result<FiniteStoreOutputFinalizationPermit<'inv, O, PP, U>, FiniteStoreExitError<O, PP, U>>
    {
        if !self
            .fields
            .assembly_borrow()
            .loan()
            .matches_output_identity(origin.identity)
        {
            return Err(self
                .fields
                .into_error(finite::FiniteStoreExitCause::Finalize(
                    finite::FiniteStoreFinalizeCause::PublicationOpen(
                        StoreRuntimeError::InvalidSourceSlot,
                    ),
                )));
        }
        let closure = match evidence {
            Some(seal) => Ok(seal.closure),
            None => self
                .fields
                .assembly_borrow()
                .loan_mut()
                .qualify_typed_output_without_evidence(),
        };
        let closure = match closure {
            Ok(closure) => closure,
            Err(_) => return Err(self.fields.into_request_error(None)),
        };
        let decision = self
            .fields
            .assembly_borrow()
            .loan_mut()
            .issue_typed_output_freeze(
                &closure,
                self.policy.output_dimension,
                self.policy.evidence_dimension,
                progress,
            );
        match decision {
            Ok(RetainedTypedOutputFreezeDecision::Ready) => {
                Ok(FiniteStoreOutputFinalizationPermit {
                    assembly: self,
                    closure,
                })
            }
            Ok(RetainedTypedOutputFreezeDecision::Interrupted { control_cause }) => {
                let cause = control_cause.clone().map_or(
                    StoreRuntimeError::SuccessOutcomeRejected,
                    StoreRuntimeError::Control,
                );
                let mut error = self
                    .fields
                    .into_error(finite::FiniteStoreExitCause::Finalize(
                        finite::FiniteStoreFinalizeCause::PublicationOpen(cause),
                    ));
                error.attach_original_freeze_control(control_cause);
                Err(error)
            }
            Ok(RetainedTypedOutputFreezeDecision::DestinationRejected { cause }) => Err(self
                .fields
                .into_error(finite::FiniteStoreExitCause::Finalize(
                    finite::FiniteStoreFinalizeCause::PublicationOpen(map_writer_error(&cause)),
                ))),
            Err(cause) => Err(self
                .fields
                .into_request_error(Some(StorePrepareError::FinalizationContainment(cause)))),
        }
    }
}

impl<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit>
    FiniteStoreOutputFinalizationPermit<'_, O, PP, U>
{
    pub fn contain(self) -> FiniteStoreExitError<O, PP, U> {
        self.assembly.fields.into_request_error(None)
    }
    pub fn reject(
        self,
        code: u32,
    ) -> Result<PreparedFiniteStoreFallback, FiniteStoreExitError<O, PP, U>> {
        self.assembly.fields.prepare_typed_output_fallback(code)
    }
    pub fn commit(
        mut self,
    ) -> Result<FiniteStoreOutputPublication, FiniteStoreExitError<O, PP, U>> {
        let raw = match self.assembly.fields.raw.finish_typed_output(self.closure) {
            Ok(raw) => raw,
            Err(failure) => return Err(self.assembly.fields.terminal_error(failure)),
        };
        let domain = self.assembly.fields.take_domain();
        let raw = raw.into_output();
        let FiniteRetainedOutputPayload::TypedOutput {
            lineage,
            outcome_evidence,
        } = raw.payload
        else {
            unreachable!("exact finite typed primary output")
        };
        Ok(FiniteStoreOutputPublication {
            lineage,
            outcome_evidence: outcome_evidence.map(|raw| StoreOutputEvidence { raw }),
            facts: FiniteStoreFacts::from_snapshot(raw.facts, StoreTerminalCause::Success, domain),
        })
    }
}

impl<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit, Kind, Tag>
    FiniteStoreEvidenceOutputPermit<'_, O, PP, U, Kind, Tag>
{
    pub fn contain(self) -> FiniteStoreExitError<O, PP, U> {
        self.permit.contain()
    }

    pub fn reject(
        self,
        code: u32,
    ) -> Result<PreparedFiniteStoreFallback, FiniteStoreExitError<O, PP, U>> {
        self.permit.reject(code)
    }

    /// Commits the original finite root and moves the pre-bound evidence owners unchanged.
    #[expect(
        clippy::type_complexity,
        reason = "the original finite commit hands off lineage, typed evidence and fixed facts"
    )]
    pub fn commit(
        self,
    ) -> Result<
        (
            StoreOutputLineage,
            PublishedOutcomeEvidenceStore<Kind, Tag>,
            FiniteStoreFacts,
        ),
        FiniteStoreExitError<O, PP, U>,
    > {
        let Self { permit, root } = self;
        let published = permit.commit()?;
        let StoreOutputEvidence { raw } = published
            .outcome_evidence
            .expect("the sealed finite evidence root retains its exact evidence table");
        Ok((
            published.lineage,
            PublishedOutcomeEvidenceStore { raw, root },
            published.facts,
        ))
    }
}

/// A parser keeps only this original-root ticket after ending the body loan.
/// Its candidate remains in the concrete core session.
pub struct PendingStoreOutput {
    policy: StoreOutputPolicy,
    domain: StoreDomainStamp,
    state: StorePublicationState,
    evidence: Option<StoreOutputEvidenceSeal>,
}

impl<'inv, O: OperationOwner, PP: ProgressPhase, U: ProgressUnit>
    StoreOutputAssembly<'inv, O, PP, U>
{
    pub fn defer_until_body_cleanup(
        self,
        evidence: Option<StoreOutputEvidenceSeal>,
    ) -> Result<PendingStoreOutput, Self> {
        let Self { inner, policy } = self;
        let RetainedStorePublicationAssembly {
            raw,
            state,
            domain,
            lineage,
        } = inner;
        match raw.defer_until_body_cleanup() {
            Ok(()) => Ok(PendingStoreOutput {
                policy,
                domain: domain.defer(),
                state,
                evidence,
            }),
            Err(raw) => Err(Self {
                policy,
                inner: RetainedStorePublicationAssembly {
                    raw,
                    state,
                    domain,
                    lineage,
                },
            }),
        }
    }
}

impl<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit> StoreInvocationRoot<O, PP, U> {
    #[expect(
        clippy::type_complexity,
        reason = "the original root returns its assembly and optional exact evidence seal together"
    )]
    pub fn resume_output(
        &mut self,
        pending: PendingStoreOutput,
    ) -> Result<
        (
            StoreOutputAssembly<'_, O, PP, U>,
            Option<StoreOutputEvidenceSeal>,
        ),
        StoreRuntimeError,
    > {
        let domain = StoreDomainLoan::resume(&mut self.domain, pending.domain)
            .ok_or(StoreRuntimeError::OwnershipUnverified)?;
        let raw = self
            .raw
            .resume_deferred_assembly()
            .ok_or(StoreRuntimeError::OwnershipUnverified)?;
        Ok((
            StoreOutputAssembly {
                policy: pending.policy,
                inner: RetainedStorePublicationAssembly {
                    raw,
                    state: pending.state,
                    domain,
                    lineage: TerminalStoreLineage::new(),
                },
            },
            pending.evidence,
        ))
    }
}

impl<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit> fmt::Debug
    for StoreOutputOpenError<'_, O, PP, U>
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.inner.fmt(f)
    }
}
impl<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit> fmt::Debug
    for StoreOutputRejection<'_, O, PP, U>
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.cause.fmt(f)
    }
}
impl fmt::Debug for StoreOutputEvidence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("StoreOutputEvidence(..)")
    }
}

#[cfg(test)]
mod tests;

impl<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit>
    finite::FiniteStoreFinalFields<'_, O, PP, U>
{
    fn prepare_typed_output_fallback(
        mut self,
        code: u32,
    ) -> Result<PreparedFiniteStoreFallback, FiniteStoreExitError<O, PP, U>> {
        match self
            .raw
            .finish_typed_output_fallback(PreparationFailureCode::domain(code))
        {
            Ok(raw) => Ok(terminal_output::finite::classify_fallback(
                raw,
                self.take_domain(),
            )),
            Err(failure) => Err(self.terminal_error(failure)),
        }
    }
}
