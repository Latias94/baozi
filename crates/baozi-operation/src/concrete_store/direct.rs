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
}

pub struct DirectStoreFinished<T, G> {
    pub output: Option<(T, G)>,
    pub resources: StoreResourceUsage,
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
        Ok(Self {
            coordinator: Some(coordinator),
            lifecycle: InvocationLifecycle::new(),
            policy,
        })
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

    /// Qualifies an existing pending root before its host performs reversible output work.
    /// Consuming completion remains responsible for recording a foreign-root rejection.
    pub fn owns_output_origin(&self, origin: &StoreOutputOrigin) -> bool {
        origin.identity == self.identity()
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
        self.view().into_execution_parts()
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
        self.view().into_execution_parts()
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
        self.view().into_execution_parts()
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
        let state = self.dimension(dimension).ok_or(StoreRuntimeError::Ledger(
            LedgerCause::UnknownPosition {
                position: dimension,
            },
        ))?;
        Ok(RetainedStoreDimensionState {
            attempted: state.attempted(),
            consumed: state.consumed(),
            live_bytes: state.current_live_bytes(),
        })
    }

    /// Completes an output with scalar observations from the original numeric roles.
    pub fn finish_output<T, G>(
        self,
        candidate: Option<(StoreOutputOrigin, T)>,
        requested: Option<u32>,
        progress: FinalProgress<PP, U>,
        reserve_generation: impl FnOnce() -> Result<G, u32>,
    ) -> Result<DirectStoreFinished<T, G>, StoreCompletionError<D>> {
        self.finish(candidate, requested, progress, Some(reserve_generation))
    }

    /// Settles the invocation and returns scalar observations without an output generation.
    pub fn finish_without_output(
        self,
        requested: Option<u32>,
        progress: FinalProgress<PP, U>,
    ) -> Result<DirectStoreFinished<Infallible, Infallible>, StoreCompletionError<D>> {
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
    ) -> Result<DirectStoreFinished<T, G>, StoreCompletionError<D>> {
        let mut candidate = match candidate {
            Some((origin, value)) if self.owns_output_origin(&origin) => Some(value),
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
        ledger.seal_ordinary_work();
        let admission = ledger.check_direct_output();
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
        self.coordinator
            .as_mut()
            .expect("live direct operation")
            .retained_ledger_mut()
            .view()
            .close_work();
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
        let resources = self
            .coordinator
            .as_ref()
            .expect("live direct operation")
            .take_terminal_resource_usage(
                self.policy.work_dimension,
                self.policy.scratch_dimension,
            );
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

#[cfg(test)]
mod tests;
