//! One direct, same-account Scene edit and its actual resource roles.

use std::num::{NonZeroU32, NonZeroU64};

use baozi_core::__scene_integration::integration::scene_output_lineage;
use baozi_core::ValidatedScene;
#[cfg(test)]
use baozi_operation::__retained_store_integration::authority::DirectStoreFinished;
use baozi_operation::__retained_store_integration::authority::{
    DirectStoreOperation, RetainedStoreReservation, RetainedStoreSharePlan, StoreActionExecution,
    StoreExecutionPolicy,
};
use baozi_operation::{
    CapacityPlan, DimensionPolicy, FinalProgress, LedgerLimits, StoreDimensionKey,
    StoreDimensionSemanticId, StoreKeyDomain, StorePhaseKey, StorePhaseSemanticId,
    StoreRuntimeError, StoreSemanticCatalogId,
};

use super::{
    PostProcessInvocationFailure, PostProcessOwner, PostProcessProgressPhase,
    PostProcessProgressUnit, RuntimePostProcessControl,
};

pub(crate) const MAX_WORK: u64 = 100_000_000;
pub(crate) const MAX_BYTES: u64 = 1024 * 1024 * 1024;
pub(crate) const REJECTION_CODE: u32 = 0x5050_0001;
const CATALOG: StoreSemanticCatalogId =
    StoreSemanticCatalogId::new(*b"baozi-postproc-3", NonZeroU32::new(2).unwrap());

pub(crate) const WORK_ACTION_CONTRACT: &str = "typed-scene-preparation-actions/v14";

#[derive(Clone, Copy)]
pub(crate) enum RuntimeDimension {
    Work = 1,
    ScratchBytes = 2,
    SceneOutput = 3,
    OutcomeEvidence = 4,
}

pub(crate) type DirectEditOperation =
    DirectStoreOperation<PostProcessOwner, PostProcessProgressPhase, PostProcessProgressUnit>;
pub(crate) type EditInvocationError = PostProcessInvocationFailure;

/// The original operation and the vocabulary needed by owned diagnostics.
pub(crate) struct EditOperation {
    pub(crate) direct: DirectEditOperation,
    pub(crate) domain: StoreKeyDomain,
    pub(crate) keys: RuntimeKeys,
}

impl EditOperation {
    pub(crate) fn with_action_execution<R, E: From<StoreRuntimeError>>(
        &mut self,
        body: impl FnOnce(&mut ActiveRuntime<'_>) -> Result<R, E>,
    ) -> Result<R, E> {
        self.direct.with_action_execution(body)
    }
}

pub(crate) struct RuntimePlan {
    keys: RuntimeKeys,
    domain: StoreKeyDomain,
    limits: LedgerLimits<StoreDimensionKey>,
}

impl RuntimePlan {
    pub(crate) const fn keys(&self) -> RuntimeKeys {
        self.keys
    }

    #[allow(
        clippy::result_large_err,
        reason = "startup failures preserve original inline cause and resources without allocating"
    )]
    pub(crate) fn start(
        self,
        source: &ValidatedScene,
        control: RuntimePostProcessControl,
    ) -> Result<EditOperation, EditInvocationError> {
        let Self {
            keys,
            domain,
            limits,
        } = self;
        match DirectEditOperation::try_new_derived(
            control,
            limits,
            &[keys.planning, keys.validation, keys.publication],
            scene_output_lineage(source),
            RetainedStoreSharePlan::new(keys.work, keys.work),
            keys.execution_policy(),
            keys.publication,
        ) {
            Ok(direct) => Ok(EditOperation {
                direct,
                domain,
                keys,
            }),
            Err(cause) => Err(PostProcessInvocationFailure::runtime(cause, domain)),
        }
    }
}

#[cfg(test)]
pub(crate) fn with_test_operation<T>(
    scene: &ValidatedScene,
    control: crate::PostProcessControl,
    body: impl FnOnce(&mut EditOperation, RuntimeKeys) -> T,
) -> (
    DirectStoreFinished<std::convert::Infallible, std::convert::Infallible>,
    T,
) {
    let plan = plan_selected_runtime(crate::PostProcessBudgets::default()).unwrap();
    let keys = plan.keys();
    let mut operation = plan.start(scene, control.into_runtime()).unwrap();
    let result = body(&mut operation, keys);
    let finished = operation
        .direct
        .finish_without_output(None, final_progress())
        .unwrap();
    (finished, result)
}

#[derive(Clone, Copy)]
pub(crate) struct RuntimeKeys {
    pub(crate) planning: StorePhaseKey,
    pub(crate) validation: StorePhaseKey,
    pub(crate) publication: StorePhaseKey,
    pub(crate) work: StoreDimensionKey,
    pub(crate) scratch: StoreDimensionKey,
    pub(crate) scene_output: StoreDimensionKey,
    pub(crate) evidence: StoreDimensionKey,
}

impl RuntimeKeys {
    fn execution_policy(self) -> StoreExecutionPolicy<StorePhaseKey, StoreDimensionKey> {
        StoreExecutionPolicy {
            phase: self.validation,
            work_dimension: self.work,
            scratch_dimension: self.scratch,
            retained_dimension: self.scene_output,
            semantic_bytes_dimension: None,
        }
    }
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
    let domain =
        StoreKeyDomain::try_new(CATALOG).map_err(PostProcessInvocationFailure::vocabulary)?;
    let phase = |local| {
        domain
            .try_admit_phase(StorePhaseSemanticId::new(
                CATALOG,
                NonZeroU64::new(local).expect("fixed phase identifiers are nonzero"),
            ))
            .expect("the fixed phase uses its original catalog")
    };
    let dimension = |kind| {
        domain
            .try_admit_dimension(dimension_semantic(kind))
            .expect("the fixed dimension uses its original catalog")
    };
    let keys = RuntimeKeys {
        planning: phase(1),
        validation: phase(2),
        publication: phase(3),
        work: dimension(RuntimeDimension::Work),
        scratch: dimension(RuntimeDimension::ScratchBytes),
        scene_output: dimension(RuntimeDimension::SceneOutput),
        evidence: dimension(RuntimeDimension::OutcomeEvidence),
    };
    let policies = [
        (
            keys.work,
            DimensionPolicy::counter(budgets.max_work_actions, budgets.max_work_actions, 0),
        ),
        (
            keys.scratch,
            DimensionPolicy::reservable_bytes(0, 0, 0, budgets.storage_bytes),
        ),
        (
            keys.scene_output,
            DimensionPolicy::reservable_bytes(0, 0, 0, budgets.storage_bytes),
        ),
        (
            keys.evidence,
            DimensionPolicy::reservable_bytes(0, 0, 0, budgets.storage_bytes),
        ),
    ];
    let limits = match LedgerLimits::with_evidence_byte_limit(
        budgets.storage_bytes,
        budgets.storage_bytes,
        policies,
    ) {
        Ok(limits) => limits,
        Err(cause) => return Err(EditInvocationError::limits(cause, domain)),
    };
    Ok(RuntimePlan {
        keys,
        domain,
        limits,
    })
}

pub(crate) const fn dimension_semantic(kind: RuntimeDimension) -> StoreDimensionSemanticId {
    StoreDimensionSemanticId::new(
        CATALOG,
        NonZeroU64::new(kind as u64).expect("the fixed runtime dimension is nonzero"),
    )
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
pub(crate) type ActiveRuntime<'op> =
    StoreActionExecution<'op, PostProcessOwner, PostProcessProgressPhase, PostProcessProgressUnit>;

/// Accounts the actual bounded leaf; control cadence is independent from numeric admission.
#[allow(
    clippy::result_large_err,
    reason = "action failures retain exact inline accounting and control causes"
)]
pub(crate) fn run_unit<R>(
    operation: &mut ActiveRuntime<'_>,
    action: impl FnOnce() -> R,
) -> Result<R, StoreRuntimeError> {
    operation.begin_action(1)?;
    let value = action();
    operation.complete_action()?;
    Ok(value)
}

/// A fixed Vec and its actual capacity charge; storage is always destroyed before its lease.
pub(crate) struct ScratchVec<T> {
    values: Option<Vec<T>>,
    reservation: Option<RetainedStoreReservation<PostProcessOwner>>,
}

impl<T> ScratchVec<T> {
    #[allow(
        clippy::result_large_err,
        reason = "allocation failure propagates inline without a second allocation"
    )]
    pub(crate) fn new(
        operation: &mut ActiveRuntime<'_>,
        keys: RuntimeKeys,
        count: usize,
    ) -> Result<Self, StoreRuntimeError> {
        let plan = CapacityPlan::for_type::<T>(0, 0, count)
            .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
        let bytes = plan
            .envelope_delta_bytes()
            .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
        let mut reservation = operation.reserve_retained(
            keys.planning,
            keys.scratch,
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
