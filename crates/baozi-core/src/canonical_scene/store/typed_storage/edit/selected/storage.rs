//! Unique metered storage for one selection's captured replacements and mappings.

use std::fmt::Debug;

use super::{LocalMapping, SceneGeometryReplacement, SelectionRow};
use baozi_operation::__retained_store_integration::authority::{
    RetainedStoreReservation, StoreActionExecution,
};
use baozi_operation::{
    CapacityPlan, OperationOwner, ProgressPhase, ProgressUnit, StoreRuntimeError,
};

/// The first replacement occupies inline storage. Multiple replacements use the original
/// invocation's admitted scratch backing. Heap rows drop before their reservation.
///
/// ```compile_fail,E0382
/// use baozi_core::__scene_integration::integration::{SceneEditTransaction, SceneGeometryPlanStorage};
/// use baozi_operation::{FinalProgress, OperationOwner, ProgressPhase, ProgressUnit};
/// fn reuse<O, PP, U, D>(
///     first: SceneEditTransaction<'_, O, PP, U, D>,
///     second: SceneEditTransaction<'_, O, PP, U, D>,
///     selection: SceneGeometryPlanStorage<O, D>,
///     progress: FinalProgress<PP, U>,
/// ) where O: OperationOwner, PP: ProgressPhase, U: ProgressUnit,
///     D: Copy + std::fmt::Debug + Send + Sync + 'static,
/// {
///     let _ = first.edit_geometry(selection, 0, progress);
///     let _ = second.edit_geometry(selection, 0, progress);
/// }
/// ```
pub struct SceneGeometryPlanStorage<O: OperationOwner, D: Copy>(SelectionRows<O, D>);

#[allow(
    clippy::large_enum_variant,
    reason = "an inline row avoids allocating scratch for a single replacement"
)]
enum SelectionRows<O: OperationOwner, D: Copy> {
    Inline(Option<SelectionRow>),
    Heap(SelectionHeap<O, D>),
}

struct SelectionHeap<O: OperationOwner, D: Copy> {
    rows: Vec<SelectionRow>,
    reservation: RetainedStoreReservation<O, D>,
}

impl SelectionRow {
    fn captured(replacement: SceneGeometryReplacement) -> Self {
        Self {
            replacement,
            mapping: LocalMapping::EMPTY,
        }
    }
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
        let Some(first) = next(operation)? else {
            return Ok(Self(SelectionRows::Inline(None)));
        };
        operation.begin_action(1)?;
        let first = SelectionRow::captured(first);
        operation.complete_action()?;
        let Some(second) = next(operation)? else {
            return Ok(Self(SelectionRows::Inline(Some(first))));
        };
        let mut storage = Self::allocate(operation, 2)?;
        operation.begin_action(1)?;
        storage.rows.push(first);
        operation.complete_action()?;
        let mut edit = second;
        loop {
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
            storage.rows.push(SelectionRow::captured(edit));
            operation.complete_action()?;
            match next(operation)? {
                Some(next) => edit = next,
                None => return Ok(Self(SelectionRows::Heap(storage))),
            }
        }
    }

    #[allow(
        clippy::result_large_err,
        reason = "rejection retains the existing inline operation failure"
    )]
    fn allocate<PP: ProgressPhase, U: ProgressUnit>(
        operation: &mut StoreActionExecution<'_, O, PP, U, D>,
        count: usize,
    ) -> Result<SelectionHeap<O, D>, StoreRuntimeError<D>> {
        let plan = CapacityPlan::for_type::<SelectionRow>(0, 0, count)
            .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
        let bytes = plan
            .envelope_delta_bytes()
            .map_err(|cause| StoreRuntimeError::Plan(cause.into()))?;
        let reservation = operation.reserve(bytes)?;
        let mut storage = SelectionHeap {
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
        Option<&RetainedStoreReservation<O, D>>,
        SceneGeometryPlanScratch<'_>,
    ) {
        let (reservation, rows) = match &mut self.0 {
            SelectionRows::Inline(row) => (None, row.as_mut_slice()),
            SelectionRows::Heap(storage) => {
                (Some(&storage.reservation), storage.rows.as_mut_slice())
            }
        };
        (reservation, SceneGeometryPlanScratch { rows })
    }

    #[cfg(test)]
    pub(in crate::canonical_scene::store) fn scratch(&mut self) -> SceneGeometryPlanScratch<'_> {
        self.build_parts().1
    }
}

#[cfg(test)]
impl<'borrow> SceneGeometryPlanScratch<'borrow> {
    pub(in crate::canonical_scene::store) fn for_test(rows: &'borrow mut [SelectionRow]) -> Self {
        Self { rows }
    }
}
