//! A short open borrows original slots; the concrete transition binds them after it ends.

use super::super::{
    RetainedStoreProducerHost, RetainedStorePublicationPlan, StoreFallbackEnvelope,
    map_writer_error,
};
use super::*;
use crate::retained::{
    RetainedAssemblyOpened, RetainedOperationLoan, RetainedPublicationAssemblyBorrow,
    RetainedPublicationBorrowFailure,
};

type RawOperationLoan<'op, O, PP, U> = RetainedOperationLoan<
    'op,
    O,
    StorePhaseKey,
    PP,
    U,
    StoreDimensionKey,
    StoreFallbackEnvelope,
    StoredBlock,
    StoredBlock,
>;

pub(in crate::concrete_store) struct StoreOperationLoan<'op, O, PP, U, L>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
{
    pub(in crate::concrete_store) raw: RawOperationLoan<'op, O, PP, U>,
    pub(in crate::concrete_store) domain: &'op StoreKeyDomain,
    lineage: PhantomData<&'op L>,
}

pub(in crate::concrete_store) enum StorePublicationOpenDecision<'op, O, PP, U, L>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
{
    Opened(StorePublicationLoan<'op, O, PP, U, L>),
    Failed {
        _operation: StoreOperationLoan<'op, O, PP, U, L>,
        _state: &'op mut StorePublicationState,
        failure: RetainedPublicationBorrowFailure<StoreDimensionKey>,
    },
}

pub(in crate::concrete_store) enum StorePublicationOpenDisposition {
    Opened(RetainedAssemblyOpened),
    Failed(RetainedPublicationBorrowFailure<StoreDimensionKey>),
}

impl<'op, O, PP, U, L> StoreOperationLoan<'op, O, PP, U, L>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
{
    pub(in crate::concrete_store) fn from_raw(
        raw: RawOperationLoan<'op, O, PP, U>,
        domain: &'op StoreKeyDomain,
    ) -> Self {
        Self {
            raw,
            domain,
            lineage: PhantomData,
        }
    }

    pub(in crate::concrete_store) fn producer_host(
        &mut self,
    ) -> RetainedStoreProducerHost<'_, O, PP, U> {
        let terminal_only = self.raw.is_terminal_only();
        RetainedStoreProducerHost {
            raw: self.raw.producer_host(),
            domain: self.domain,
            terminal_only,
        }
    }

    pub(in crate::concrete_store) fn qualify_failure_validation_work(
        &mut self,
        ordinary_work_dimension: StoreDimensionKey,
        max_evidence_members: usize,
        validation_work_limit: u64,
    ) -> Result<(), StoreRuntimeError> {
        self.raw
            .preflight_failure_validation_work()
            .map_err(|cause| map_writer_error(&cause))?;
        if self.raw.is_terminal_only() {
            return Err(StoreRuntimeError::FallbackOnly);
        }
        if !self.domain.owns_dimension(ordinary_work_dimension) {
            return Err(StoreRuntimeError::ForeignDimensionDomain {
                dimension: ordinary_work_dimension,
            });
        }
        self.producer_host().poll()?;
        self.raw
            .qualify_failure_validation_work(
                ordinary_work_dimension,
                max_evidence_members,
                validation_work_limit,
            )
            .map_err(|cause| map_writer_error(&cause))
    }

    pub(in crate::concrete_store) fn validate_publication_plan_keys(
        &self,
        plan: &RetainedStorePublicationPlan,
    ) -> Result<(), StoreRuntimeError> {
        if let Some(policy) = plan.typed_output_policy() {
            policy.validate(self.domain)?;
            self.validate_writer_keys(
                policy.phase,
                [policy.scratch_dimension, policy.retained_dimension],
            )?;
        }
        for table in plan.tables_for_validation().into_iter().flatten() {
            let (phase, dimensions) = table.keys_for_publication_validation();
            self.validate_writer_keys(phase, dimensions)?;
        }
        Ok(())
    }

    pub(in crate::concrete_store) fn validate_writer_keys(
        &self,
        phase: StorePhaseKey,
        dimensions: [StoreDimensionKey; 2],
    ) -> Result<(), StoreRuntimeError> {
        if !self.domain.owns_phase(phase) {
            return Err(StoreRuntimeError::ForeignPhaseDomain { phase });
        }
        for dimension in dimensions {
            if !self.domain.owns_dimension(dimension) {
                return Err(StoreRuntimeError::ForeignDimensionDomain { dimension });
            }
        }
        if !self.raw.contains_phase(phase)
            || dimensions
                .into_iter()
                .any(|dimension| !self.raw.contains_dimension(dimension))
        {
            return Err(StoreRuntimeError::InvalidPublicationPlan);
        }
        Ok(())
    }

    pub(in crate::concrete_store) fn open_publication_loan(
        self,
        plan: RetainedStorePublicationPlan,
        state: &'op mut StorePublicationState,
    ) -> StorePublicationOpenDecision<'op, O, PP, U, L> {
        match self.raw.try_publication_assembly(plan.into_raw()) {
            Ok(raw) => StorePublicationOpenDecision::Opened(StorePublicationLoan {
                raw: RetainedPublicationAssemblyBorrow::from_loan(raw),
                domain: self.domain,
                state,
                lineage: self.lineage,
            }),
            Err(error) => {
                let (raw, failure) = error.into_borrowed_failure();
                StorePublicationOpenDecision::Failed {
                    _operation: Self {
                        raw,
                        domain: self.domain,
                        lineage: self.lineage,
                    },
                    _state: state,
                    failure,
                }
            }
        }
    }
}

impl<O, PP, U, L> StorePublicationOpenDecision<'_, O, PP, U, L>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
{
    pub(in crate::concrete_store) fn into_disposition(
        self,
    ) -> Result<StorePublicationOpenDisposition, StoreRuntimeError> {
        match self {
            Self::Opened(ordinary) => ordinary
                .raw
                .opened_stamp()
                .map(StorePublicationOpenDisposition::Opened)
                .ok_or(StoreRuntimeError::ConstructionInvariantUnverified),
            Self::Failed {
                _operation: _,
                _state: _,
                failure,
            } => Ok(StorePublicationOpenDisposition::Failed(failure)),
        }
    }
}
