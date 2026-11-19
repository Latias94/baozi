//! One source-owned Scene edit and its invocation-local resource roles.

#[cfg(test)]
use baozi_core::__scene_integration::integration::SceneEditDirectCompletion;
use baozi_core::__scene_integration::integration::SceneEditTransaction;
use baozi_core::ValidatedScene;
use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, RetainedStorage, RetainedStoreReservation, StoreActionExecution,
    StoreExecutionPolicy,
};
use baozi_operation::{
    CapacityPlan, DimensionPolicy, FinalProgress, LedgerLimits, StoreRuntimeError,
};

use super::{
    PostProcessDimension, PostProcessInvocationFailure, PostProcessOwner, PostProcessProgressPhase,
    PostProcessProgressUnit, RuntimePostProcessControl,
};

pub(crate) const MAX_WORK: u64 = 100_000_000;
pub(crate) const MAX_BYTES: u64 = 1024 * 1024 * 1024;
pub(crate) const REJECTION_CODE: u32 = 0x5050_0001;
pub(crate) const WORK_ACTION_CONTRACT: &str = "typed-scene-preparation-actions/v1";

pub(crate) type DirectEditOperation = DirectStoreOperation<
    PostProcessOwner,
    PostProcessProgressPhase,
    PostProcessProgressUnit,
    PostProcessDimension,
>;
pub(crate) type DirectEditTransaction<'scene> = SceneEditTransaction<
    'scene,
    PostProcessOwner,
    PostProcessProgressPhase,
    PostProcessProgressUnit,
    PostProcessDimension,
>;
pub(crate) type EditInvocationError = PostProcessInvocationFailure;

pub(crate) struct RuntimePlan {
    limits: LedgerLimits<PostProcessDimension>,
}

impl RuntimePlan {
    #[allow(
        clippy::result_large_err,
        reason = "startup failures preserve original inline cause and resources without allocating"
    )]
    pub(crate) fn start<'scene>(
        self,
        source: &'scene mut ValidatedScene,
        control: RuntimePostProcessControl,
    ) -> Result<DirectEditTransaction<'scene>, EditInvocationError> {
        self.start_operation(control)
            .map(|operation| DirectEditTransaction::from_operation(source, operation))
    }

    #[allow(
        clippy::result_large_err,
        reason = "startup failures preserve original inline cause and resources without allocating"
    )]
    pub(crate) fn start_operation(
        self,
        control: RuntimePostProcessControl,
    ) -> Result<DirectEditOperation, EditInvocationError> {
        let Self { limits } = self;
        DirectEditOperation::try_new(
            control,
            limits,
            StoreExecutionPolicy {
                work_dimension: PostProcessDimension::Work as usize,
                scratch_dimension: PostProcessDimension::ScratchBytes as usize,
                retained_dimension: PostProcessDimension::SceneOutput as usize,
                semantic_bytes_dimension: None,
            },
        )
        .map_err(PostProcessInvocationFailure::runtime)
    }
}

#[cfg(test)]
pub(crate) fn with_test_operation<T>(
    scene: &mut ValidatedScene,
    control: crate::PostProcessControl,
    body: impl FnOnce(&mut DirectEditTransaction<'_>) -> T,
) -> (SceneEditDirectCompletion<PostProcessDimension>, T) {
    let plan = plan_selected_runtime(crate::PostProcessBudgets::default()).unwrap();
    let mut transaction = plan.start(scene, control.into_runtime()).unwrap();
    let result = body(&mut transaction);
    let finished = transaction
        .finish_without_output(None, final_progress())
        .unwrap();
    (finished, result)
}

#[cfg(test)]
pub(crate) fn test_startup_scratch_bytes(scene: &mut ValidatedScene) -> u64 {
    let (finished, ()) = with_test_operation(scene, crate::PostProcessControl::default(), |_| ());
    finished.resources.peak_staging_bytes()
}

#[allow(
    clippy::result_large_err,
    reason = "planning failures preserve original inline cause and resources without allocating"
)]
pub(crate) fn plan_runtime() -> Result<RuntimePlan, EditInvocationError> {
    plan_selected_runtime(crate::PostProcessBudgets::default())
}

#[allow(
    clippy::result_large_err,
    reason = "planning failures preserve original inline cause and resources without allocating"
)]
pub(crate) fn plan_selected_runtime(
    budgets: crate::PostProcessBudgets,
) -> Result<RuntimePlan, EditInvocationError> {
    let policies = [
        (
            PostProcessDimension::Work,
            DimensionPolicy::counter(budgets.max_work_actions, budgets.max_work_actions),
        ),
        (
            PostProcessDimension::ScratchBytes,
            DimensionPolicy::reservable_bytes(0, 0, budgets.storage_bytes),
        ),
        (
            PostProcessDimension::SceneOutput,
            DimensionPolicy::reservable_bytes(0, 0, budgets.storage_bytes),
        ),
        (
            PostProcessDimension::OutcomeEvidence,
            DimensionPolicy::reservable_bytes(0, 0, budgets.storage_bytes),
        ),
    ];
    let limits = match LedgerLimits::with_evidence_byte_limit(
        budgets.storage_bytes,
        budgets.storage_bytes,
        policies.into_iter(),
    ) {
        Ok(limits) => limits,
        Err(cause) => return Err(EditInvocationError::limits(cause)),
    };
    Ok(RuntimePlan { limits })
}

pub(crate) const fn final_progress()
-> FinalProgress<PostProcessProgressPhase, PostProcessProgressUnit> {
    FinalProgress::new(
        PostProcessProgressPhase::Publication,
        PostProcessProgressUnit::Scene,
        1,
    )
}

/// One concrete execution region on the original numeric loan.
pub(crate) type ActiveRuntime<'op> = StoreActionExecution<
    'op,
    PostProcessOwner,
    PostProcessProgressPhase,
    PostProcessProgressUnit,
    PostProcessDimension,
>;

/// Accounts the actual bounded leaf; control cadence is independent from numeric admission.
#[allow(
    clippy::result_large_err,
    reason = "action failures retain exact inline accounting and control causes"
)]
pub(crate) fn run_unit<R>(
    operation: &mut ActiveRuntime<'_>,
    action: impl FnOnce() -> R,
) -> Result<R, StoreRuntimeError<PostProcessDimension>> {
    operation.begin_action(1)?;
    let value = action();
    operation.complete_action()?;
    Ok(value)
}

/// A fixed Vec and its actual capacity charge; storage is destroyed before its reservation.
pub(crate) struct ScratchVec<T> {
    values: Option<Vec<T>>,
    reservation: Option<RetainedStoreReservation<PostProcessOwner, PostProcessDimension>>,
}

impl<T> ScratchVec<T> {
    #[allow(
        clippy::result_large_err,
        reason = "allocation failure propagates inline without a second allocation"
    )]
    pub(crate) fn new(
        operation: &mut ActiveRuntime<'_>,
        count: usize,
    ) -> Result<Self, StoreRuntimeError<PostProcessDimension>> {
        let plan = CapacityPlan::for_type::<T>(0, 0, count)
            .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
        let bytes = plan
            .envelope_delta_bytes()
            .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
        let mut reservation =
            operation.reserve_retained(PostProcessDimension::ScratchBytes as usize, bytes)?;
        let mut values = Vec::new();
        if values
            .try_reserve_exact(plan.allocator_additional())
            .is_err()
        {
            reservation.release_storage(values);
            return Err(StoreRuntimeError::AllocationFailed);
        }
        let actual = match plan.finish(values.len(), values.capacity()) {
            Ok(bytes) => bytes,
            Err(cause) => {
                reservation.release_storage(values);
                return Err(StoreRuntimeError::Plan(cause.into()));
            }
        };
        if let Err(cause) = operation.resize(&mut reservation, actual) {
            reservation.release_storage(values);
            return Err(cause);
        }
        Ok(Self {
            values: Some(values),
            reservation: Some(reservation),
        })
    }

    pub(crate) fn values(&self) -> &Vec<T> {
        self.values
            .as_ref()
            .expect("a live scratch owner has storage")
    }

    pub(crate) fn values_mut(&mut self) -> &mut Vec<T> {
        self.values
            .as_mut()
            .expect("a live scratch owner has storage")
    }

    /// Grows only actual payload rows, admitting both allocations during a bounded move.
    #[allow(clippy::result_large_err)]
    pub(crate) fn push(
        &mut self,
        operation: &mut ActiveRuntime<'_>,
        value: T,
    ) -> Result<(), StoreRuntimeError<PostProcessDimension>> {
        if self.values().len() == self.values().capacity() {
            let count = self
                .values()
                .len()
                .checked_add(1)
                .and_then(usize::checked_next_power_of_two)
                .ok_or(StoreRuntimeError::AccountingOverflow)?;
            let mut replacement = Self::new(operation, count)?;
            for row in self.values_mut().drain(..) {
                run_unit(operation, || replacement.values_mut().push(row))?;
            }
            *self = replacement;
        }
        run_unit(operation, || self.values_mut().push(value))
    }

    pub(crate) fn into_storage(mut self) -> RetainedStorage<Vec<T>> {
        let values = self
            .values
            .take()
            .expect("a live scratch owner has storage");
        let reservation = self
            .reservation
            .take()
            .expect("a live scratch owner retains its capacity charge");
        #[cfg(test)]
        crate::prepare::cleanup_tests::record(
            crate::prepare::cleanup_tests::Event::GeneratedBufferCaptured {
                address: values.as_ptr() as usize,
                len: values.len(),
                capacity: values.capacity(),
            },
        );
        reservation.bind_storage(values)
    }
}

impl<T> Drop for ScratchVec<T> {
    fn drop(&mut self) {
        if let Some(reservation) = self.reservation.take() {
            #[cfg(test)]
            let released = self
                .values
                .as_ref()
                .map(|values| (values.as_ptr() as usize, values.len(), values.capacity()));
            reservation.release_storage(self.values.take());
            #[cfg(test)]
            if let Some((address, len, capacity)) = released {
                crate::prepare::cleanup_tests::record(
                    crate::prepare::cleanup_tests::Event::ScratchDropped {
                        address,
                        len,
                        capacity,
                    },
                );
            }
        }
    }
}

#[cfg(test)]
#[path = "runtime/execution_tests.rs"]
mod execution_tests;
