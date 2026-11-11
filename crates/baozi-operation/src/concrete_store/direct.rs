use super::*;

/// One coordinator and physical account, consumed by its domain's eventual completion.
pub struct DirectStoreOperation<O, PP, U>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
{
    pub(super) raw:
        Option<crate::retained::DirectOperation<O, StorePhaseKey, PP, U, StoreDimensionKey>>,
    pub(super) domain: Option<StoreKeyDomain>,
    pub(super) policy: StoreOutputPolicy,
    terminal_storage: Option<RetainedStoreReservation<O>>,
}

pub struct DirectStoreFinished<T, G> {
    pub output: Option<(T, G, crate::retained::StoreOutputLineage)>,
    pub ledger_evidence: StoreLedgerEvidence,
    pub control_cause: Option<ControlCause>,
}

impl<O, PP, U> DirectStoreOperation<O, PP, U>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
{
    pub fn try_new(
        control: OperationControl<PP, U>,
        plan: StoreLedgerPlan,
        account: PhysicalStorageAccount,
        share: RetainedStoreSharePlan,
        policy: StoreOutputPolicy,
    ) -> Result<Self, StoreRuntimeError> {
        let (domain, limits, phases) = plan.into_parts();
        policy.validate(&domain)?;
        let raw = crate::retained::DirectOperation::try_new(
            control,
            limits,
            &phases,
            account,
            share.into_raw(),
        )
        .map_err(StoreRuntimeError::Ledger)?;
        let mut owner = Self {
            raw: Some(raw),
            domain: Some(domain),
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
            policy.phase,
            policy.evidence_dimension,
            bytes,
            allocations,
        )?);
        Ok(owner)
    }

    pub fn account(&self) -> &PhysicalStorageAccount {
        self.raw.as_ref().expect("live direct operation").account()
    }

    pub fn poll(&mut self) -> Result<(), StoreRuntimeError> {
        self.raw
            .as_mut()
            .expect("live direct operation")
            .poll()
            .map_err(StoreRuntimeError::Control)
    }

    pub fn check_execution_running(&self) -> Result<(), StoreRuntimeError> {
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
        dimensions: [StoreDimensionKey; N],
        amounts: [u64; N],
    ) -> Result<(), StoreRuntimeError> {
        let hints =
            dimensions.map(|key| usize::try_from(key.local_id().get() - 1).unwrap_or(usize::MAX));
        self.raw
            .as_mut()
            .expect("live direct operation")
            .admit_service_work(dimensions, amounts, hints)
            .map_err(execution::map_execution_error)
    }

    #[cfg(test)]
    fn dimension_state(
        &self,
        dimension: StoreDimensionKey,
    ) -> Result<RetainedStoreDimensionState, StoreRuntimeError> {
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

    pub fn finish_output<T, G>(
        mut self,
        candidate: Option<(StoreOutputOrigin, T)>,
        requested: Option<u32>,
        progress: FinalProgress<PP, U>,
        reserve_generation: impl FnOnce() -> Result<G, u32>,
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
            .finish(
                candidate,
                requested,
                self.policy.output_dimension,
                progress,
                reserve_generation,
            )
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
            ledger_evidence: StoreLedgerEvidence::from_direct_snapshot(
                snapshot,
                terminal_cause,
                self.domain.take().expect("original direct domain"),
            ),
            control_cause,
        })
    }
}

impl<O: OperationOwner, PP: ProgressPhase, U: ProgressUnit> Drop
    for DirectStoreOperation<O, PP, U>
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
