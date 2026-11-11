//! The concrete operation policy for a direct, same-account Scene edit.

use std::num::{NonZeroU32, NonZeroU64};

use baozi_core::__scene_integration::integration::SceneEditTransaction;
use baozi_operation::__retained_store_integration::authority::{
    FiniteRetainedStoreOperation, FiniteRetainedStoreStartPlan, FiniteStoreEntry,
    FiniteStoreExitError, FiniteStoreInvocationRoot, FiniteStoreLedgerPlan,
    FiniteStoreOutputAssembly, PendingFiniteStoreOperation, RetainedStoreReservation,
    RetainedStoreSharePlan, RetainedStoreWriterPlan, StoreActionExecution, StoreOutputPolicy,
};
use baozi_operation::{
    CapacityPlan, DimensionPolicy, FinalProgress, RetainedStoreBatchLimits,
    RetainedStoreBlockTablePlan, RetainedStoreFailureTerminalWorkPlan, StoreDimensionKey,
    StoreDimensionSemanticId, StoreFallbackEnvelope, StoreKeyDomain, StorePhaseKey,
    StorePhaseSemanticId, StoreRuntimeError, StoreSemanticCatalogId,
};

use super::{PostProcessOwner, PostProcessProgressPhase, PostProcessProgressUnit};

pub(crate) const MAX_WORK: u64 = 100_000_000;
pub(crate) const MAX_BYTES: u64 = 1024 * 1024 * 1024;
pub(crate) const REJECTION_CODE: u32 = 0x5050_0001;
const CATALOG: StoreSemanticCatalogId =
    StoreSemanticCatalogId::new(*b"baozi-postproc-3", NonZeroU32::MIN);

pub(crate) const WORK_ACTION_CONTRACT: &str = "typed-scene-preparation-actions/v13";

#[derive(Clone, Copy)]
pub(crate) enum RuntimeDimension {
    Work = 1,
    ScratchBytes = 2,
    SceneOutput = 3,
    OutcomeEvidence = 4,
    FailureTerminalWork = 5,
    TerminalEvidenceRecords = 6,
}

pub(crate) type EditRoot =
    FiniteStoreInvocationRoot<PostProcessOwner, PostProcessProgressPhase, PostProcessProgressUnit>;

pub(crate) type EditOperation<'inv> = FiniteRetainedStoreOperation<
    'inv,
    PostProcessOwner,
    PostProcessProgressPhase,
    PostProcessProgressUnit,
>;

pub(crate) type EditOutputAssembly<'inv> = FiniteStoreOutputAssembly<
    'inv,
    PostProcessOwner,
    PostProcessProgressPhase,
    PostProcessProgressUnit,
>;

pub(crate) type EditInvocationError =
    FiniteStoreExitError<PostProcessOwner, PostProcessProgressPhase, PostProcessProgressUnit>;

#[cfg(test)]
pub(crate) fn with_test_operation<T>(
    scene: &baozi_core::ValidatedScene,
    control: crate::PostProcessControl,
    mut body: impl for<'inv> FnMut(&mut EditOperation<'inv>, RuntimeKeys) -> T,
) -> (baozi_operation::__retained_store_integration::authority::PreparedFiniteStoreEvidenceOnlyOutcome, T){
    use baozi_core::__scene_integration::integration::scene_output_lineage;
    let (keys, ledger, plan) = plan_selected_runtime(
        writer_limits().unwrap(),
        crate::PostProcessBudgets::default(),
    )
    .unwrap();
    let mut root = EditRoot::new();
    let mut entry = FiniteStoreEntry::new(scene_output_lineage(scene).account());
    let mut operation = root
        .bind_output(&mut entry, control.into_runtime(), ledger, plan)
        .unwrap()
        .attach()
        .unwrap();
    let result = body(&mut operation, keys);
    drop(body);
    (
        operation
            .prepare_evidence_only_success(final_progress())
            .unwrap(),
        result,
    )
}

#[expect(
    clippy::result_large_err,
    reason = "the original finite error retains its domain and owning residue without allocating on failure"
)]
pub(crate) fn finish_unattached(
    root: &mut EditRoot,
    entry: &mut FiniteStoreEntry<'_>,
    pending: Result<PendingFiniteStoreOperation, StoreRuntimeError>,
) -> Result<baozi_operation::FiniteStoreFacts, EditInvocationError> {
    let pending = pending.map_err(|cause| root.capture_body_error(cause))?;
    root.finish_output_unattached(pending, entry, final_progress())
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
    pub(crate) fn output_policy(self) -> StoreOutputPolicy {
        StoreOutputPolicy {
            phase: self.validation,
            work_dimension: self.work,
            scratch_dimension: self.scratch,
            retained_dimension: self.scene_output,
            output_dimension: self.scene_output,
            evidence_dimension: self.evidence,
            semantic_bytes_dimension: None,
        }
    }

    pub(crate) fn evidence_plan(
        self,
    ) -> Result<RetainedStoreBlockTablePlan, baozi_operation::StorePlanError> {
        let members = SceneEditTransaction::max_evidence_members();
        RetainedStoreBlockTablePlan::new(
            RetainedStoreWriterPlan::new(
                self.publication,
                self.evidence,
                self.evidence,
                writer_limits()?,
            ),
            members,
            members,
        )
    }
}

pub(crate) fn writer_limits() -> Result<RetainedStoreBatchLimits, baozi_operation::StorePlanError> {
    RetainedStoreBatchLimits::new(SceneEditTransaction::max_evidence_members() + 1, 4)
}

pub(crate) fn plan_runtime(
    writer_limits: RetainedStoreBatchLimits,
) -> Option<(
    RuntimeKeys,
    FiniteStoreLedgerPlan,
    FiniteRetainedStoreStartPlan,
)> {
    plan_selected_runtime(writer_limits, crate::PostProcessBudgets::default())
}

pub(crate) fn plan_selected_runtime(
    writer_limits: RetainedStoreBatchLimits,
    budgets: crate::PostProcessBudgets,
) -> Option<(
    RuntimeKeys,
    FiniteStoreLedgerPlan,
    FiniteRetainedStoreStartPlan,
)> {
    let domain = StoreKeyDomain::try_new(CATALOG).ok()?;
    let phase =
        |local| domain.try_admit_phase(StorePhaseSemanticId::new(CATALOG, NonZeroU64::new(local)?));
    let dimension = |kind| domain.try_admit_dimension(dimension_semantic(kind));
    let keys = RuntimeKeys {
        planning: phase(1)?,
        validation: phase(2)?,
        publication: phase(3)?,
        work: dimension(RuntimeDimension::Work)?,
        scratch: dimension(RuntimeDimension::ScratchBytes)?,
        scene_output: dimension(RuntimeDimension::SceneOutput)?,
        evidence: dimension(RuntimeDimension::OutcomeEvidence)?,
    };
    let terminal = dimension(RuntimeDimension::FailureTerminalWork)?;
    let terminal_records = dimension(RuntimeDimension::TerminalEvidenceRecords)?;
    // The typed evidence table admits this fixed closure at startup. Origin copies use ordinary
    // work; typed rejection discards their table and keeps the original minimal fallback.
    let terminal_work = RetainedStoreFailureTerminalWorkPlan::with_evidence_work(
        terminal,
        SceneEditTransaction::max_evidence_members(),
        SceneEditTransaction::failure_field_work(),
        SceneEditTransaction::failure_field_work(),
        budgets.max_work_actions,
        budgets.max_work_actions,
    )
    .ok()?;
    let policies = [
        (
            keys.work,
            DimensionPolicy::counter(
                terminal_work.ordinary_attempted_work_limit(),
                terminal_work.ordinary_consumed_work_limit(),
                0,
            ),
        ),
        (
            keys.scratch,
            DimensionPolicy::reservable_bytes(0, 0, 0, budgets.storage_bytes),
        ),
        (
            keys.scene_output,
            DimensionPolicy::reservable_bytes(0, 0, 1, budgets.storage_bytes),
        ),
        (
            keys.evidence,
            DimensionPolicy::reservable_bytes(0, 0, 0, budgets.storage_bytes)
                .with_published_outcome_evidence_limit(
                    SceneEditTransaction::max_evidence_members() as u64,
                ),
        ),
        (terminal, terminal_work.requirement().dimension_policy()),
        (
            terminal_records,
            DimensionPolicy::counter(0, 0, 0).with_published_outcome_evidence_limit(2),
        ),
    ];
    let ledger = FiniteStoreLedgerPlan::try_new(
        domain,
        budgets.storage_bytes,
        budgets.storage_bytes,
        policies,
        [keys.planning, keys.validation, keys.publication],
    )
    .ok()?;
    let start = FiniteRetainedStoreStartPlan::new(
        RetainedStoreWriterPlan::new(
            keys.publication,
            keys.evidence,
            keys.evidence,
            writer_limits,
        ),
        RetainedStoreSharePlan::new(keys.work, keys.work),
        StoreFallbackEnvelope::new(REJECTION_CODE),
        terminal_records,
        1,
        terminal_work,
    );
    Some((keys, ledger, start))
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

/// One concrete execution region; all borrowed roles end before consuming the edit owner.
pub(crate) type ActiveRuntime<'op> =
    StoreActionExecution<'op, PostProcessOwner, PostProcessProgressPhase, PostProcessProgressUnit>;

pub(crate) fn with_execution<R, E: From<StoreRuntimeError>>(
    operation: &mut EditOperation<'_>,
    keys: RuntimeKeys,
    action: impl FnOnce(&mut ActiveRuntime<'_>) -> Result<R, E>,
) -> Result<R, E> {
    operation.with_action_execution(keys.work, action)
}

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
