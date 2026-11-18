//! Unique metered storage for one selection's captured replacements and mappings.

use std::fmt::Debug;

use super::{LocalMapping, SceneGeometryReplacement, SelectionRow};
use baozi_operation::__retained_store_integration::authority::{
    RetainedStoreReservation, StoreActionExecution,
};
use baozi_operation::{
    CapacityPlan, OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError,
};

/// One invocation owns this scratch through construction and central validation of edit evidence.
/// Rows drop before their reservation; destroy the owner before terminal preparation.
pub struct SceneGeometryPlanStorage<'input, O: OperationOwner, D: Copy> {
    rows: Vec<SelectionRow<'input, O, D>>,
    reservation: RetainedStoreReservation<O, D>,
}

/// Exclusive selection capability. Retention takes each generated field exactly once;
/// the same rows keep their source mapping for profile and postflight evidence.
pub struct SceneGeometryPlanScratch<'borrow, 'input, O: OperationOwner, D: Copy> {
    rows: &'borrow mut [SelectionRow<'input, O, D>],
}

impl<'borrow, 'input, O: OperationOwner, D: Copy> SceneGeometryPlanScratch<'borrow, 'input, O, D> {
    #[cfg(test)]
    pub(in crate::canonical_scene::store) fn replacements(
        &self,
    ) -> impl ExactSizeIterator<Item = &SceneGeometryReplacement<'input, O, D>> {
        self.rows.iter().map(|row| &row.replacement)
    }

    pub(super) fn into_rows(self) -> &'borrow mut [SelectionRow<'input, O, D>] {
        self.rows
    }
}

impl<'input, O: OperationOwner, D: Copy> SceneGeometryPlanStorage<'input, O, D> {
    #[allow(
        clippy::result_large_err,
        reason = "rejection retains the existing inline operation failure"
    )]
    /// Uses the ordinary action region's entry, reservation and successful-exit checkpoints.
    /// Captures each descriptor once, before source qualification and mapping in canonical order.
    pub fn try_new<PP: ProgressPhase, U: ProgressUnit>(
        operation: &mut StoreActionExecution<'_, O, PP, U, D>,
        scratch_dimension: usize,
        mut replacements: impl ExactSizeIterator<Item = SceneGeometryReplacement<'input, O, D>>,
    ) -> Result<Self, StoreRuntimeError<D>>
    where
        D: Debug + Send + Sync + 'static,
    {
        let count = replacements.len();
        let plan = CapacityPlan::for_type::<SelectionRow<'input, O, D>>(0, 0, count)
            .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
        let bytes = plan
            .envelope_delta_bytes()
            .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
        let reservation = operation.reserve_retained(scratch_dimension, bytes)?;
        let mut storage = Self {
            rows: Vec::new(),
            reservation,
        };
        let rows = &mut storage.rows;
        if rows.try_reserve_exact(plan.allocator_additional()).is_err() {
            return Err(StoreRuntimeError::AllocationFailed);
        }
        let actual = plan
            .finish(0, rows.capacity())
            .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
        operation.resize(&mut storage.reservation, actual)?;
        for _ in 0..count {
            operation.begin_action(1)?;
            let captured = replacements.next().map(|replacement| {
                rows.push(SelectionRow {
                    replacement,
                    mapping: LocalMapping::EMPTY,
                });
            });
            operation.complete_action()?;
            captured.ok_or(StoreRuntimeError::ConstructionInvariantUnverified)?;
        }
        if replacements.next().is_some() {
            return Err(StoreRuntimeError::ConstructionInvariantUnverified);
        }
        Ok(storage)
    }

    pub fn scratch(&mut self) -> SceneGeometryPlanScratch<'_, 'input, O, D> {
        SceneGeometryPlanScratch {
            rows: self.rows.as_mut_slice(),
        }
    }
}

#[cfg(test)]
impl<'borrow, 'input, O: OperationOwner, D: Copy> SceneGeometryPlanScratch<'borrow, 'input, O, D> {
    pub(in crate::canonical_scene::store) fn for_test(
        rows: &'borrow mut [SelectionRow<'input, O, D>],
    ) -> Self {
        Self { rows }
    }
}
