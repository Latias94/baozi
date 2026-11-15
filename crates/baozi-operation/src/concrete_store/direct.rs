use super::*;
use crate::LedgerLimits;
use crate::coordinator::OperationCoordinator;
use crate::retained::{
    ExclusiveOperationParts, ExecutionError, InvocationLifecycle, OperationInvocationView,
    PreparationFailureClass, PreparationFailureCode, StoreExecutionState, check_execution_state,
    check_failure_storage_state, check_service_state, record_terminal_cause_with_precedence,
};
use std::convert::Infallible;

/// One invocation coordinator, consumed by its domain's eventual completion.
pub struct DirectStoreOperation<O, PP, U, D>
where
    O: OperationOwner,
    PP: ProgressPhase,
    U: ProgressUnit,
    D: Copy + fmt::Debug + Send + Sync + 'static,
{
    coordinator: Option<OperationCoordinator<O, PP, U, D>>,
    lifecycle: InvocationLifecycle,
    pub(super) policy: StoreExecutionPolicy,
    terminal_storage: Option<RetainedStoreReservation<O, D>>,
}

pub struct DirectStoreFinished<T, G, R = crate::retained::RetainedStorage<crate::LedgerSnapshot>> {
    pub output: Option<(T, G)>,
    pub resources: R,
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

        policy: StoreExecutionPolicy,
    ) -> Result<Self, StoreRuntimeError<D>> {
        Self::validate_start(&limits, policy)?;
        let coordinator =
            OperationCoordinator::try_new(control, limits).map_err(StoreRuntimeError::Ledger)?;
        let mut owner = Self {
            coordinator: Some(coordinator),
            lifecycle: InvocationLifecycle::new(),
            policy,
            terminal_storage: None,
        };
        let bytes = owner
            .coordinator
            .as_ref()
            .expect("live direct operation")
            .retained_ledger()
            .terminal_snapshot_backing_capacity()
            .map_err(|cause| StoreRuntimeError::Ledger(LedgerCause::Evidence { cause }))?;
        if let Some(bytes) = bytes {
            owner.terminal_storage =
                Some(owner.reserve_initial_storage(policy.scratch_dimension, bytes)?);
        }
        Ok(owner)
    }

    fn validate_start(
        limits: &LedgerLimits<D>,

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
        {
            limits
                .validate_position(dimension)
                .map_err(StoreRuntimeError::Ledger)?;
        }
        Ok(())
    }

    pub fn poll(&mut self) -> Result<(), StoreRuntimeError<D>> {
        self.coordinator
            .as_mut()
            .expect("live direct operation")
            .poll()
            .inspect_err(|cause| {
                record_terminal_cause_with_precedence(
                    &self.lifecycle.sticky_terminal_cause,
                    PreparationFailureCode::from_control(cause),
                );
            })
            .map_err(StoreRuntimeError::Control)
    }

    pub fn check_execution_running(&self) -> Result<(), StoreRuntimeError<D>> {
        check_execution_state(
            &self.lifecycle.sticky_terminal_cause,
            &self.lifecycle.execution_state,
            || {
                self.coordinator
                    .as_ref()
                    .expect("live direct operation")
                    .recorded_control_cause()
            },
        )
        .map_err(execution::map_execution_error)
    }

    pub fn settle_importer_return(&self) {
        StoreExecutionState::settle_caught_unwind(
            &self.lifecycle.execution_state,
            &self.lifecycle.sticky_terminal_cause,
        );
    }

    pub fn record_requested_failure(&self, code: u32) {
        record_terminal_cause_with_precedence(
            &self.lifecycle.sticky_terminal_cause,
            PreparationFailureCode::domain(code),
        );
    }

    pub fn admit_service_work<const N: usize>(
        &mut self,
        positions: [usize; N],
        amounts: [u64; N],
    ) -> Result<(), StoreRuntimeError<D>> {
        self.view()
            .admit_service_work(positions, amounts)
            .map_err(execution::map_execution_error)
    }

    pub(super) fn identity(&self) -> crate::ledger::LedgerIdentity {
        self.coordinator
            .as_ref()
            .expect("live direct operation")
            .retained_ledger()
            .as_read()
            .identity()
    }

    pub(super) fn exclusive_parts(
        &mut self,
    ) -> Result<ExclusiveOperationParts<'_, O, PP, U, D>, ExecutionError<D>> {
        let coordinator = self.coordinator.as_ref().expect("live direct operation");
        check_execution_state(
            &self.lifecycle.sticky_terminal_cause,
            &self.lifecycle.execution_state,
            || coordinator.recorded_control_cause(),
        )?;
        self.view().into_exclusive_parts()
    }

    pub(super) fn service_parts(
        &mut self,
    ) -> Result<ExclusiveOperationParts<'_, O, PP, U, D>, ExecutionError<D>> {
        check_service_state(
            &self.lifecycle.sticky_terminal_cause,
            &self.lifecycle.execution_state,
            || {
                self.coordinator
                    .as_ref()
                    .expect("live direct operation")
                    .recorded_control_cause()
            },
        )?;
        self.view().into_service_parts()
    }

    pub(super) fn failure_storage_parts(
        &mut self,
    ) -> Result<ExclusiveOperationParts<'_, O, PP, U, D>, ExecutionError<D>> {
        check_failure_storage_state(
            &self.lifecycle.sticky_terminal_cause,
            &self.lifecycle.execution_state,
            || {
                self.coordinator
                    .as_ref()
                    .expect("live direct operation")
                    .recorded_control_cause()
            },
        )?;
        self.view().into_service_parts()
    }

    fn view(&mut self) -> OperationInvocationView<'_, O, PP, U, D> {
        OperationInvocationView::new(
            self.coordinator
                .as_mut()
                .expect("live direct operation")
                .view(),
            &mut self.lifecycle,
        )
    }

    #[cfg(test)]
    pub(super) fn dimension(&self, dimension: usize) -> Option<crate::ledger::DimensionState> {
        self.coordinator
            .as_ref()
            .expect("live direct operation")
            .retained_ledger()
            .dimension_state(dimension)
            .ok()
    }

    #[cfg(test)]
    pub(super) fn test_shared_probe(&self) -> crate::ledger::LedgerTestProbe<D> {
        self.coordinator
            .as_ref()
            .expect("live direct operation")
            .retained_ledger()
            .test_shared_probe()
    }

    #[cfg(test)]
    fn dimension_state(
        &self,
        dimension: usize,
    ) -> Result<RetainedStoreDimensionState, StoreRuntimeError<D>> {
        let snapshot = self.dimension(dimension).ok_or(StoreRuntimeError::Ledger(
            LedgerCause::UnknownPosition {
                position: dimension,
            },
        ))?;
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
    ) -> Result<DirectStoreFinished<T, G>, StoreCompletionError<D>> {
        let storage = self.terminal_storage.take();
        let finished = self.finish(
            candidate,
            requested,
            progress,
            Some(reserve_generation),
            |coordinator| coordinator.take_terminal_snapshot(),
        )?;
        let storage = storage.ok_or(StoreCompletionError::Ledger(
            LedgerCause::FinalSnapshotShapeMismatch,
        ))?;
        Ok(DirectStoreFinished {
            output: finished.output,
            resources: storage.bind_storage(finished.resources),
            terminal_cause: finished.terminal_cause,
            control_cause: finished.control_cause,
        })
    }

    /// Settles the original invocation without reserving a generation or publication identity.
    pub fn finish_without_output(
        mut self,
        requested: Option<u32>,
        progress: FinalProgress<PP, U>,
    ) -> Result<DirectStoreFinished<Infallible, Infallible>, StoreCompletionError<D>> {
        let storage = self.terminal_storage.take();
        let finished = self.finish(
            None,
            requested,
            progress,
            None::<fn() -> Result<Infallible, u32>>,
            |coordinator| coordinator.take_terminal_snapshot(),
        )?;
        let storage = storage.ok_or(StoreCompletionError::Ledger(
            LedgerCause::FinalSnapshotShapeMismatch,
        ))?;
        Ok(DirectStoreFinished {
            output: finished.output,
            resources: storage.bind_storage(finished.resources),
            terminal_cause: finished.terminal_cause,
            control_cause: finished.control_cause,
        })
    }

    /// Completes an output with scalar observations from the original numeric roles.
    pub fn finish_output_with_usage<T, G>(
        self,
        candidate: Option<(StoreOutputOrigin, T)>,
        requested: Option<u32>,
        progress: FinalProgress<PP, U>,
        reserve_generation: impl FnOnce() -> Result<G, u32>,
    ) -> Result<DirectStoreFinished<T, G, StoreResourceUsage>, StoreCompletionError<D>> {
        let policy = self.policy;
        self.finish(
            candidate,
            requested,
            progress,
            Some(reserve_generation),
            |coordinator| {
                coordinator
                    .take_terminal_resource_usage(policy.work_dimension, policy.scratch_dimension)
            },
        )
    }

    /// Settles the invocation and returns scalar observations without an output generation.
    pub fn finish_without_output_with_usage(
        self,
        requested: Option<u32>,
        progress: FinalProgress<PP, U>,
    ) -> Result<
        DirectStoreFinished<Infallible, Infallible, StoreResourceUsage>,
        StoreCompletionError<D>,
    > {
        let policy = self.policy;
        self.finish(
            None,
            requested,
            progress,
            None::<fn() -> Result<Infallible, u32>>,
            |coordinator| {
                coordinator
                    .take_terminal_resource_usage(policy.work_dimension, policy.scratch_dimension)
            },
        )
    }

    fn finish<T, G, R>(
        mut self,
        candidate: Option<(StoreOutputOrigin, T)>,
        requested: Option<u32>,
        progress: FinalProgress<PP, U>,
        reserve_generation: Option<impl FnOnce() -> Result<G, u32>>,
        export_resources: impl FnOnce(
            &mut OperationCoordinator<O, PP, U, D>,
        ) -> Result<(R, Option<LedgerCause<D>>), LedgerCause<D>>,
    ) -> Result<DirectStoreFinished<T, G, R>, StoreCompletionError<D>> {
        let mut candidate = match candidate {
            Some((origin, value)) if origin.identity == self.identity() => Some(value),
            Some((_, value)) => {
                drop(value);
                record_terminal_cause_with_precedence(
                    &self.lifecycle.sticky_terminal_cause,
                    PreparationFailureCode::product_graph(0x444f_0002),
                );
                None
            }
            None => None,
        };
        if let Some(code) = requested {
            self.record_requested_failure(code);
        }
        self.settle_importer_return();
        let output_required = reserve_generation.is_some();
        let state = self.lifecycle.execution_state.get();
        let handled_body_error = !output_required
            && state == StoreExecutionState::KnownError
            && matches!(
                self.lifecycle.sticky_terminal_cause.get(),
                Some(cause) if cause.class() == PreparationFailureClass::Requested
            );
        if (candidate.is_some() || !output_required)
            && state != StoreExecutionState::Running
            && !handled_body_error
        {
            record_terminal_cause_with_precedence(
                &self.lifecycle.sticky_terminal_cause,
                PreparationFailureCode::product_graph(StoreExecutionState::ABANDONED),
            );
        }
        if output_required
            && candidate.is_none()
            && self.lifecycle.sticky_terminal_cause.get().is_none()
        {
            self.record_requested_failure(0x444f_0001);
        }
        if self.lifecycle.sticky_terminal_cause.get().is_some() {
            drop(candidate.take());
        }
        let ledger = self
            .coordinator
            .as_mut()
            .expect("live direct operation")
            .retained_ledger_mut();
        let admission = ledger
            .seal_ordinary_work()
            .and_then(|()| ledger.check_direct_output());
        if admission.is_err() {
            record_terminal_cause_with_precedence(
                &self.lifecycle.sticky_terminal_cause,
                PreparationFailureCode::ledger(),
            );
            drop(candidate.take());
        }
        let control = self
            .coordinator
            .as_mut()
            .expect("live direct operation")
            .view()
            .try_prepare_terminal_control(progress);
        let control_cause = self.lifecycle.record_terminal_gate(control);
        let disposal = self.view().close_terminal_owners();
        let control_cause = control_cause.or(disposal);
        if self.lifecycle.sticky_terminal_cause.get().is_some() {
            drop(candidate.take());
        }
        let generation =
            if let (true, Some(reserve_generation)) = (candidate.is_some(), reserve_generation) {
                match reserve_generation() {
                    Ok(generation) => Some(generation),
                    Err(code) => {
                        self.record_requested_failure(code);
                        drop(candidate.take());
                        None
                    }
                }
            } else {
                None
            };
        let committed = self
            .coordinator
            .as_mut()
            .expect("live direct operation")
            .retained_ledger_mut()
            .finish_direct_output();
        if let Err(cause) = committed {
            record_terminal_cause_with_precedence(
                &self.lifecycle.sticky_terminal_cause,
                PreparationFailureCode::ledger(),
            );
            drop(candidate.take());
            if self
                .coordinator
                .as_mut()
                .expect("live direct operation")
                .retained_ledger_mut()
                .finish_direct_output()
                .is_err()
            {
                return Err(StoreCompletionError::Ledger(cause));
            }
        }
        let resources = export_resources(self.coordinator.as_mut().expect("live direct operation"));
        // Committed allocation owners keep only weak attribution edges into this ledger.
        // Destroy it before a candidate can drop or the domain can expose those owners.
        drop(self.coordinator.take());
        let (resources, residue) = match resources {
            Ok(resources) => resources,
            Err(cause) => {
                drop(candidate.take());
                return Err(StoreCompletionError::Ledger(cause));
            }
        };
        if let Some(cause) = residue {
            drop(candidate.take());
            return Err(StoreCompletionError::Ledger(cause));
        }
        let cause = self.lifecycle.sticky_terminal_cause.get();
        let output = candidate.zip(generation);
        let terminal_cause = cause.map_or(StoreTerminalCause::Success, |cause| {
            StoreTerminalCause::Failure(StorePreparationFailure::from_raw(cause))
        });
        Ok(DirectStoreFinished {
            output,
            resources,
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
        // Keep the reservation here until backing and coordinator ownership are gone.
        if let Some(coordinator) = self.coordinator.as_mut() {
            coordinator
                .retained_ledger_mut()
                .discard_terminal_snapshot_backing();
        }
        drop(self.coordinator.take());
        if let Some(storage) = self.terminal_storage.take() {
            storage.release_storage(());
        }
    }
}

#[cfg(test)]
mod tests;
