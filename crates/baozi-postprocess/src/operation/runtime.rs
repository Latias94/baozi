//! One direct, same-account Scene edit and its actual resource roles.

use baozi_core::__scene_integration::integration::scene_output_lineage;
use baozi_core::ValidatedScene;
#[cfg(test)]
use baozi_operation::__retained_store_integration::authority::DirectStoreFinished;
use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, RetainedStoreReservation, RetainedStoreSharePlan, StoreActionExecution,
    StoreExecutionPolicy,
};
use baozi_operation::{
    CapacityPlan, DimensionPolicy, FinalProgress, LedgerLimits, StoreRuntimeError,
};

use super::{
    PostProcessDimension, PostProcessInvocationFailure, PostProcessLedgerPhase, PostProcessOwner,
    PostProcessProgressPhase, PostProcessProgressUnit, RuntimePostProcessControl,
};

pub(crate) const MAX_WORK: u64 = 100_000_000;
pub(crate) const MAX_BYTES: u64 = 1024 * 1024 * 1024;
pub(crate) const REJECTION_CODE: u32 = 0x5050_0001;
pub(crate) const WORK_ACTION_CONTRACT: &str = "typed-scene-preparation-actions/v15";

pub(crate) type DirectEditOperation = DirectStoreOperation<
    PostProcessOwner,
    PostProcessProgressPhase,
    PostProcessProgressUnit,
    PostProcessLedgerPhase,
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
    pub(crate) fn start(
        self,
        source: &ValidatedScene,
        control: RuntimePostProcessControl,
    ) -> Result<DirectEditOperation, EditInvocationError> {
        let Self { limits } = self;
        DirectEditOperation::try_new_derived(
            control,
            limits,
            &[
                PostProcessLedgerPhase::Planning,
                PostProcessLedgerPhase::Validation,
                PostProcessLedgerPhase::Publication,
            ],
            scene_output_lineage(source),
            RetainedStoreSharePlan::new(PostProcessDimension::Work, PostProcessDimension::Work),
            StoreExecutionPolicy {
                phase: PostProcessLedgerPhase::Validation,
                work_dimension: PostProcessDimension::Work,
                scratch_dimension: PostProcessDimension::ScratchBytes,
                retained_dimension: PostProcessDimension::SceneOutput,
                semantic_bytes_dimension: None,
            },
            PostProcessLedgerPhase::Publication,
        )
        .map_err(PostProcessInvocationFailure::runtime)
    }
}

#[cfg(test)]
pub(crate) fn with_test_operation<T>(
    scene: &ValidatedScene,
    control: crate::PostProcessControl,
    body: impl FnOnce(&mut DirectEditOperation) -> T,
) -> (
    DirectStoreFinished<
        std::convert::Infallible,
        std::convert::Infallible,
        PostProcessLedgerPhase,
        PostProcessDimension,
    >,
    T,
) {
    let plan = plan_selected_runtime(crate::PostProcessBudgets::default()).unwrap();
    let mut operation = plan.start(scene, control.into_runtime()).unwrap();
    let result = body(&mut operation);
    let finished = operation
        .finish_without_output(None, final_progress())
        .unwrap();
    (finished, result)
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
        policies,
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
    PostProcessLedgerPhase,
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

/// A fixed Vec and its actual capacity charge; storage is always destroyed before its lease.
pub(crate) struct ScratchVec<T> {
    values: Option<Vec<T>>,
    reservation: Option<
        RetainedStoreReservation<PostProcessOwner, PostProcessLedgerPhase, PostProcessDimension>,
    >,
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
        let mut reservation = operation.reserve_retained(
            PostProcessLedgerPhase::Planning,
            PostProcessDimension::ScratchBytes,
            bytes,
            u64::from(bytes != 0),
        )?;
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
