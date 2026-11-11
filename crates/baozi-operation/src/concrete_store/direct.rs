use super::*;
use crate::LedgerLimits;
use std::convert::Infallible;

/// One coordinator and physical account, consumed by its domain's eventual completion.
pub struct DirectStoreOperation<O, PP, U, P = StorePhaseKey, D = StoreDimensionKey>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
{
    pub(super) raw: Option<crate::retained::DirectOperation<O, P, PP, U, D>>,
    pub(super) policy: StoreExecutionPolicy<P, D>,
    terminal_storage: Option<RetainedStoreReservation<O, P, D>>,
}

pub struct DirectStoreFinished<T, G, P = StorePhaseKey, D = StoreDimensionKey> {
    pub output: Option<(T, G, crate::retained::StoreOutputLineage)>,
    pub snapshot: crate::retained::RetainedStorage<crate::LedgerSnapshot<P, D>>,
    pub terminal_cause: StoreTerminalCause,
    pub control_cause: Option<ControlCause>,
}

impl<O, PP, U, P, D> DirectStoreOperation<O, PP, U, P, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
{
    pub fn try_new(
        control: OperationControl<PP, U>,
        limits: LedgerLimits<D>,
        phases: &[P],
        account: PhysicalStorageAccount,
        share: RetainedStoreSharePlan<D>,
        policy: StoreExecutionPolicy<P, D>,
        snapshot_phase: P,
    ) -> Result<Self, StoreRuntimeError<D>> {
        Self::validate_start(&limits, phases, share, policy, snapshot_phase)?;
        let raw = crate::retained::DirectOperation::try_new(
            control,
            limits,
            phases,
            account,
            share.into_raw(),
        )
        .map_err(StoreRuntimeError::Ledger)?;
        Self::from_raw(raw, policy, snapshot_phase)
    }

    /// Starts one metered invocation on the exact immutable source's physical account.
    pub fn try_new_derived(
        control: OperationControl<PP, U>,
        limits: LedgerLimits<D>,
        phases: &[P],
        source: &crate::retained::StoreOutputLineage,
        share: RetainedStoreSharePlan<D>,
        policy: StoreExecutionPolicy<P, D>,
        snapshot_phase: P,
    ) -> Result<Self, StoreRuntimeError<D>> {
        Self::validate_start(&limits, phases, share, policy, snapshot_phase)?;
        let raw = crate::retained::DirectOperation::try_new_derived(
            control,
            limits,
            phases,
            source,
            share.into_raw(),
        )
        .map_err(|cause| map_writer_error(&cause))?;
        Self::from_raw(raw, policy, snapshot_phase)
    }

    fn validate_start(
        limits: &LedgerLimits<D>,
        phases: &[P],
        share: RetainedStoreSharePlan<D>,
        policy: StoreExecutionPolicy<P, D>,
        snapshot_phase: P,
    ) -> Result<(), StoreRuntimeError<D>> {
        if !phases.contains(&policy.phase) || !phases.contains(&snapshot_phase) {
            return Err(StoreRuntimeError::Ledger(LedgerCause::UnknownPhase));
        }
        for dimension in [
            Some(policy.work_dimension),
            Some(policy.scratch_dimension),
            Some(policy.retained_dimension),
            policy.semantic_bytes_dimension,
        ]
        .into_iter()
        .flatten()
        .chain(share.into_raw().charges().map(|(dimension, _)| dimension))
        {
            if limits.dimension(dimension).is_none() {
                return Err(StoreRuntimeError::Ledger(LedgerCause::UnknownDimension {
                    dimension,
                }));
            }
        }
        Ok(())
    }

    fn from_raw(
        raw: crate::retained::DirectOperation<O, P, PP, U, D>,
        policy: StoreExecutionPolicy<P, D>,
        snapshot_phase: P,
    ) -> Result<Self, StoreRuntimeError<D>> {
        let mut owner = Self {
            raw: Some(raw),
            policy,
            terminal_storage: None,
        };
        let (bytes, allocations) = owner
            .raw
            .as_ref()
            .expect("live direct operation")
            .snapshot_backing_capacity()
            .map_err(|cause| StoreRuntimeError::Ledger(LedgerCause::Evidence { cause }))?;
        owner.terminal_storage = Some(owner.reserve_initial_storage(
            snapshot_phase,
            policy.scratch_dimension,
            bytes,
            allocations,
        )?);
        Ok(owner)
    }

    pub fn account(&self) -> &PhysicalStorageAccount {
        self.raw.as_ref().expect("live direct operation").account()
    }

    pub fn poll(&mut self) -> Result<(), StoreRuntimeError<D>> {
        self.raw
            .as_mut()
            .expect("live direct operation")
            .poll()
            .map_err(StoreRuntimeError::Control)
    }

    pub fn check_execution_running(&self) -> Result<(), StoreRuntimeError<D>> {
        self.raw
            .as_ref()
            .expect("live direct operation")
            .check_execution_running()
            .map_err(execution::map_execution_error)
    }

    pub fn settle_importer_return(&self) {
        self.raw
            .as_ref()
            .expect("live direct operation")
            .settle_importer_return();
    }

    pub fn record_requested_failure(&self, code: u32) {
        self.raw
            .as_ref()
            .expect("live direct operation")
            .record_requested_failure(code);
    }

    pub fn admit_service_work<const N: usize>(
        &mut self,
        dimensions: [D; N],
        amounts: [u64; N],
        hints: [usize; N],
    ) -> Result<(), StoreRuntimeError<D>> {
        self.raw
            .as_mut()
            .expect("live direct operation")
            .admit_service_work(dimensions, amounts, hints)
            .map_err(execution::map_execution_error)
    }

    #[cfg(test)]
    fn dimension_state(
        &self,
        dimension: D,
    ) -> Result<RetainedStoreDimensionState, StoreRuntimeError<D>> {
        let snapshot = self
            .raw
            .as_ref()
            .expect("live direct operation")
            .dimension(dimension)
            .ok_or(StoreRuntimeError::Ledger(LedgerCause::UnknownDimension {
                dimension,
            }))?;
        Ok(RetainedStoreDimensionState {
            attempted: snapshot.attempted(),
            consumed: snapshot.consumed(),
            live_bytes: snapshot.current_live_bytes(),
        })
    }

    #[allow(
        clippy::result_large_err,
        reason = "terminal containment must return its original inline evidence without allocation"
    )]
    pub fn finish_output<T, G>(
        self,
        candidate: Option<(StoreOutputOrigin, T)>,
        requested: Option<u32>,
        progress: FinalProgress<PP, U>,
        reserve_generation: impl FnOnce() -> Result<G, u32>,
    ) -> Result<DirectStoreFinished<T, G, P, D>, StorePrepareError> {
        self.finish(candidate, requested, progress, Some(reserve_generation))
    }

    /// Settles the original invocation without reserving a generation or publication identity.
    #[allow(
        clippy::result_large_err,
        reason = "terminal containment must return its original inline evidence without allocation"
    )]
    pub fn finish_without_output(
        self,
        requested: Option<u32>,
        progress: FinalProgress<PP, U>,
    ) -> Result<DirectStoreFinished<Infallible, Infallible, P, D>, StorePrepareError> {
        self.finish(
            None,
            requested,
            progress,
            None::<fn() -> Result<Infallible, u32>>,
        )
    }

    #[allow(
        clippy::result_large_err,
        reason = "terminal containment must return its original inline evidence without allocation"
    )]
    fn finish<T, G>(
        mut self,
        candidate: Option<(StoreOutputOrigin, T)>,
        requested: Option<u32>,
        progress: FinalProgress<PP, U>,
        reserve_generation: Option<impl FnOnce() -> Result<G, u32>>,
    ) -> Result<DirectStoreFinished<T, G, P, D>, StorePrepareError> {
        let candidate = match candidate {
            Some((origin, value))
                if origin.identity
                    == self.raw.as_ref().expect("live direct operation").identity() =>
            {
                Some(value)
            }
            Some((_, value)) => {
                drop(value);
                self.raw
                    .as_ref()
                    .expect("live direct operation")
                    .reject_foreign_output();
                None
            }
            None => None,
        };
        let reservation = scopeguard::guard(
            self.terminal_storage
                .take()
                .expect("startup admitted terminal storage"),
            |reservation| reservation.release_storage(()),
        );
        let finished = self
            .raw
            .take()
            .expect("live direct operation")
            .finish(candidate, requested, progress, reserve_generation)
            .map_err(StorePrepareError::FinalizationContainment)?;
        let crate::retained::DirectOperationFinished {
            output,
            snapshot,
            cause,
            control_cause,
        } = finished;
        let snapshot = scopeguard::ScopeGuard::into_inner(reservation)
            .bind_storage(snapshot)
            .expect("startup owns the snapshot physical lease");
        let terminal_cause = cause.map_or(StoreTerminalCause::Success, |cause| {
            StoreTerminalCause::Failure(StorePreparationFailure::from_raw(cause))
        });
        Ok(DirectStoreFinished {
            output,
            snapshot,
            terminal_cause,
            control_cause,
        })
    }
}

impl<
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    P: Copy + Ord + fmt::Debug + Send + Sync + 'static,
    D: Copy + Ord + fmt::Debug + Send + Sync + 'static,
> Drop for DirectStoreOperation<O, PP, U, P, D>
{
    fn drop(&mut self) {
        if let Some(raw) = self.raw.as_mut() {
            raw.discard_snapshot_backing();
        }
        drop(self.raw.take());
        if let Some(storage) = self.terminal_storage.take() {
            storage.release_storage(());
        }
    }
}

#[cfg(test)]
mod tests;
