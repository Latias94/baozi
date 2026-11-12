use super::*;
use crate::LedgerLimits;
use std::convert::Infallible;

/// One coordinator and physical account, consumed by its domain's eventual completion.
pub struct DirectStoreOperation<O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
{
    pub(super) raw: Option<crate::retained::DirectOperation<O, PP, U, D>>,
    pub(super) policy: StoreExecutionPolicy,
    terminal_storage: Option<RetainedStoreReservation<O, D>>,
}

pub struct DirectStoreFinished<T, G> {
    pub output: Option<(T, G, crate::retained::StoreOutputLineage)>,
    pub snapshot: crate::retained::RetainedStorage<crate::LedgerSnapshot>,
    pub terminal_cause: StoreTerminalCause,
    pub control_cause: Option<ControlCause>,
}

impl<O, PP, U, D> DirectStoreOperation<O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
{
    pub fn try_new(
        control: OperationControl<PP, U>,
        limits: LedgerLimits<D>,

        account: PhysicalStorageAccount,
        share: RetainedStoreSharePlan,
        policy: StoreExecutionPolicy,
    ) -> Result<Self, StoreRuntimeError<D>> {
        Self::validate_start(&limits, share, policy)?;
        let raw =
            crate::retained::DirectOperation::try_new(control, limits, account, share.into_raw())
                .map_err(StoreRuntimeError::Ledger)?;
        Self::from_raw(raw, policy)
    }

    /// Starts one metered invocation on the exact immutable source's physical account.
    pub fn try_new_derived(
        control: OperationControl<PP, U>,
        limits: LedgerLimits<D>,

        source: &crate::retained::StoreOutputLineage,
        share: RetainedStoreSharePlan,
        policy: StoreExecutionPolicy,
    ) -> Result<Self, StoreRuntimeError<D>> {
        Self::validate_start(&limits, share, policy)?;
        let raw = crate::retained::DirectOperation::try_new_derived(
            control,
            limits,
            source,
            share.into_raw(),
        )
        .map_err(|cause| map_writer_error(&cause))?;
        Self::from_raw(raw, policy)
    }

    fn validate_start(
        limits: &LedgerLimits<D>,

        share: RetainedStoreSharePlan,
        policy: StoreExecutionPolicy,
    ) -> Result<(), StoreRuntimeError<D>> {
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
            limits
                .validate_position(dimension)
                .map_err(StoreRuntimeError::Ledger)?;
        }
        Ok(())
    }

    fn from_raw(
        raw: crate::retained::DirectOperation<O, PP, U, D>,
        policy: StoreExecutionPolicy,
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
        owner.terminal_storage =
            Some(owner.reserve_initial_storage(policy.scratch_dimension, bytes, allocations)?);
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
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<(), StoreRuntimeError<D>> {
        self.raw
            .as_mut()
            .expect("live direct operation")
            .admit_service_work(positions, amounts)
            .map_err(execution::map_execution_error)
    }

    #[cfg(test)]
    fn dimension_state(
        &self,
        dimension: usize,
    ) -> Result<RetainedStoreDimensionState, StoreRuntimeError<D>> {
        let snapshot = self
            .raw
            .as_ref()
            .expect("live direct operation")
            .dimension(dimension)
            .ok_or(StoreRuntimeError::Ledger(LedgerCause::UnknownPosition {
                position: dimension,
            }))?;
        Ok(RetainedStoreDimensionState {
            attempted: snapshot.attempted(),
            consumed: snapshot.consumed(),
            live_bytes: snapshot.current_live_bytes(),
        })
    }

    pub fn finish_output<T, G>(
        self,
        candidate: Option<(StoreOutputOrigin, T)>,
        requested: Option<u32>,
        progress: FinalProgress<PP, U>,
        reserve_generation: impl FnOnce() -> Result<G, u32>,
    ) -> Result<DirectStoreFinished<T, G>, StorePrepareError> {
        self.finish(candidate, requested, progress, Some(reserve_generation))
    }

    /// Settles the original invocation without reserving a generation or publication identity.
    pub fn finish_without_output(
        self,
        requested: Option<u32>,
        progress: FinalProgress<PP, U>,
    ) -> Result<DirectStoreFinished<Infallible, Infallible>, StorePrepareError> {
        self.finish(
            None,
            requested,
            progress,
            None::<fn() -> Result<Infallible, u32>>,
        )
    }

    fn finish<T, G>(
        mut self,
        candidate: Option<(StoreOutputOrigin, T)>,
        requested: Option<u32>,
        progress: FinalProgress<PP, U>,
        reserve_generation: Option<impl FnOnce() -> Result<G, u32>>,
    ) -> Result<DirectStoreFinished<T, G>, StorePrepareError> {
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
    D: Copy + fmt::Debug + Send + Sync + 'static,
> Drop for DirectStoreOperation<O, PP, U, D>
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
