//! Unique metered storage for one selection's captured replacements and mappings.

use std::fmt::Debug;

use super::{LocalMapping, SceneGeometryReplacement, SelectionRow};
use baozi_operation::__retained_store_integration::authority::{
    RetainedStoreReservation, StoreActionExecution,
};
use baozi_operation::{
    CapacityPlan, OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError,
};

/// The original invocation's scratch row covers the table through construction and validation.
/// Rows drop before their reservation. Terminal completion requires the reservation to be released.
///
/// ```compile_fail,E0382
/// use baozi_core::__scene_integration::integration::{SceneEditTransaction, SceneGeometryPlanStorage};
/// use baozi_core::SceneValidationLimits;
/// use baozi_operation::{OperationOwner, ProgressPhase, ProgressUnit};
/// fn reuse<O, PP, U, D>(
///     edit: &mut SceneEditTransaction<'_, O, PP, U, D>,
///     selection: SceneGeometryPlanStorage<O, D>,
/// ) where O: OperationOwner, PP: ProgressPhase, U: ProgressUnit,
///     D: Copy + std::fmt::Debug + Send + Sync + 'static,
/// {
///     let _ = edit.build_geometry(selection, SceneValidationLimits::default(), 0);
///     let _ = edit.build_geometry(selection, SceneValidationLimits::default(), 0);
/// }
/// ```
pub struct SceneGeometryPlanStorage<O: OperationOwner, D: Copy> {
    rows: Vec<SelectionRow>,
    reservation: RetainedStoreReservation<O, D>,
}

/// Private construction loan. Only the consuming transaction can lend captured rows.
pub(in crate::canonical_scene::store) struct SceneGeometryPlanScratch<'borrow> {
    rows: &'borrow mut [SelectionRow],
}

impl<'borrow> SceneGeometryPlanScratch<'borrow> {
    #[cfg(test)]
    pub(in crate::canonical_scene::store) fn replacements(
        &self,
    ) -> impl ExactSizeIterator<Item = &SceneGeometryReplacement> {
        self.rows.iter().map(|row| &row.replacement)
    }

    pub(super) fn into_rows(self) -> &'borrow mut [SelectionRow] {
        self.rows
    }
}

impl<O: OperationOwner, D: Copy + Debug + Send + Sync + 'static> SceneGeometryPlanStorage<O, D> {
    #[allow(
        clippy::result_large_err,
        reason = "rejection retains the existing inline operation failure"
    )]
    pub fn try_collect<PP: ProgressPhase, U: ProgressUnit, E: From<StoreRuntimeError<D>>>(
        operation: &mut StoreActionExecution<'_, O, PP, U, D>,
        mut next: impl FnMut(
            &mut StoreActionExecution<'_, O, PP, U, D>,
        ) -> Result<Option<SceneGeometryReplacement>, E>,
    ) -> Result<Self, E> {
        let mut replacement = next(operation)?;
        let mut storage = Self::allocate(operation, usize::from(replacement.is_some()))?;
        while let Some(edit) = replacement {
            if storage.rows.len() == storage.rows.capacity() {
                let capacity = storage
                    .rows
                    .len()
                    .checked_add(1)
                    .and_then(usize::checked_next_power_of_two)
                    .ok_or(StoreRuntimeError::AccountingOverflow)?;
                let mut grown = Self::allocate(operation, capacity)?;
                for row in storage.rows.drain(..) {
                    operation.begin_action(1)?;
                    grown.rows.push(row);
                    operation.complete_action()?;
                }
                storage = grown;
            }
            operation.begin_action(1)?;
            storage.rows.push(SelectionRow {
                replacement: edit,
                mapping: LocalMapping::EMPTY,
            });
            operation.complete_action()?;
            replacement = next(operation)?;
        }
        Ok(storage)
    }

    #[allow(
        clippy::result_large_err,
        reason = "rejection retains the existing inline operation failure"
    )]
    fn allocate<PP: ProgressPhase, U: ProgressUnit>(
        operation: &mut StoreActionExecution<'_, O, PP, U, D>,
        count: usize,
    ) -> Result<Self, StoreRuntimeError<D>> {
        let plan = CapacityPlan::for_type::<SelectionRow>(0, 0, count)
            .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
        let bytes = plan
            .envelope_delta_bytes()
            .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
        let reservation = operation.reserve(bytes)?;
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
        Ok(storage)
    }

    pub(in crate::canonical_scene::store) fn build_parts(
        &mut self,
    ) -> (
        &RetainedStoreReservation<O, D>,
        SceneGeometryPlanScratch<'_>,
    ) {
        (
            &self.reservation,
            SceneGeometryPlanScratch {
                rows: self.rows.as_mut_slice(),
            },
        )
    }

    #[cfg(test)]
    pub(in crate::canonical_scene::store) fn scratch(&mut self) -> SceneGeometryPlanScratch<'_> {
        SceneGeometryPlanScratch {
            rows: self.rows.as_mut_slice(),
        }
    }
}

#[cfg(test)]
impl<'borrow> SceneGeometryPlanScratch<'borrow> {
    pub(in crate::canonical_scene::store) fn for_test(rows: &'borrow mut [SelectionRow]) -> Self {
        Self { rows }
    }
}
