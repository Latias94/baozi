//! Capacity-qualified builders called only inside central retained admission.

use baozi_operation::{CapacityPlan, CapacityPlanError, StorePlanError};

use crate::canonical_scene::store::production::Presence;

use super::*;

#[derive(Debug, thiserror::Error)]
pub(in crate::canonical_scene::store) enum TypedStorageBuildError<E> {
    #[error("typed Scene storage allocation failed")]
    AllocationFailed,
    #[error("typed Scene storage capacity violated its admitted plan")]
    Capacity(#[source] CapacityPlanError),
    #[error("typed Scene storage disagrees with its sealed construction description")]
    Invariant,
    #[error("typed Scene storage construction was interrupted")]
    Control(#[source] E),
}

pub(in crate::canonical_scene::store) type BuildResult<T, E> = Result<T, TypedStorageBuildError<E>>;

/// Action-scoped work adapter; admission and counters stay in operation.
pub(in crate::canonical_scene::store) trait TypedStorageBuildControl {
    type Error;
    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error>;
    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error>;

    fn run_bounded_unit<R>(
        &mut self,
        _max_cost: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error> {
        self.run_unit(action)
    }
}

impl<C: TypedStorageBuildControl + ?Sized> TypedStorageBuildControl for &mut C {
    type Error = C::Error;

    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        C::run_unit(self, action)
    }

    fn run_string_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error> {
        C::run_string_unit(self, action)
    }

    fn run_bounded_unit<R>(
        &mut self,
        max_cost: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error> {
        C::run_bounded_unit(self, max_cost, action)
    }
}

pub(in crate::canonical_scene::store) fn capacity<T>(
    count: u64,
) -> Result<CapacityPlan, StorePlanError> {
    CapacityPlan::for_type::<T>(
        0,
        0,
        usize::try_from(count).map_err(|_| StorePlanError::SizeOverflow)?,
    )
    .map_err(StorePlanError::Capacity)
}

pub(in crate::canonical_scene::store) fn count_work<const N: usize>(
    plans: [CapacityPlan; N],
) -> Result<u64, StorePlanError> {
    plans.into_iter().try_fold(0_u64, |sum, plan| {
        sum.checked_add(
            u64::try_from(plan.desired_capacity()).map_err(|_| StorePlanError::SizeOverflow)?,
        )
        .ok_or(StorePlanError::SizeOverflow)
    })
}

pub(in crate::canonical_scene::store) fn allocate<T, E>(
    plan: CapacityPlan,
) -> BuildResult<Vec<T>, E> {
    let mut values = Vec::new();
    values
        .try_reserve_exact(plan.allocator_additional())
        .map_err(|_| TypedStorageBuildError::AllocationFailed)?;
    plan.finish(0, values.capacity())
        .map_err(TypedStorageBuildError::Capacity)?;
    Ok(values)
}

pub(in crate::canonical_scene::store) fn push<T, C: TypedStorageBuildControl>(
    values: &mut Vec<T>,
    plan: CapacityPlan,
    value: T,
    unit: &mut C,
) -> BuildResult<(), C::Error> {
    if values.len() >= plan.desired_capacity() || values.len() == values.capacity() {
        return Err(TypedStorageBuildError::Invariant);
    }
    unit.run_unit(|| values.push(value))
        .map_err(TypedStorageBuildError::Control)?;
    Ok(())
}

pub(super) fn append<T: Copy, C: TypedStorageBuildControl>(
    values: &mut Vec<T>,
    plan: CapacityPlan,
    source: &[T],
    unit: &mut C,
) -> BuildResult<TableRange<T>, C::Error> {
    let start = values.len();
    for &value in source {
        push(values, plan, value, unit)?;
    }
    Ok(TableRange::new(start, source.len()))
}

pub(super) fn append_name<C: TypedStorageBuildControl>(
    text: &mut Vec<u8>,
    plan: CapacityPlan,
    name: Presence<&str>,
    unit: &mut C,
) -> BuildResult<Option<TextRange>, C::Error> {
    let Presence::Present(name) = name else {
        return Ok(None);
    };
    let start = text.len();
    for byte in name.bytes() {
        if text.len() >= plan.desired_capacity() || text.len() == text.capacity() {
            return Err(TypedStorageBuildError::Invariant);
        }
        unit.run_string_unit(|| text.push(byte))
            .map_err(TypedStorageBuildError::Control)?;
    }
    Ok(Some(TextRange(TableRange::new(start, name.len()))))
}

pub(in crate::canonical_scene::store) fn finish<T, E>(
    values: &Vec<T>,
    plan: CapacityPlan,
) -> BuildResult<(u64, u64), E> {
    if values.len() != plan.desired_capacity() {
        return Err(TypedStorageBuildError::Invariant);
    }
    let bytes = plan
        .finish(0, values.capacity())
        .map_err(TypedStorageBuildError::Capacity)?;
    Ok((bytes, u64::from(bytes != 0)))
}

/// Sums already-qualified backing allocations; shared-owner overhead is admitted by operation.
pub(in crate::canonical_scene::store) fn backing_totals<E, const N: usize>(
    capacities: [(u64, u64); N],
) -> BuildResult<(u64, u64), E> {
    capacities.into_iter().try_fold(
        (0_u64, 0_u64),
        |(bytes, allocations), (next_bytes, next_allocations)| {
            Ok((
                bytes
                    .checked_add(next_bytes)
                    .ok_or(TypedStorageBuildError::Invariant)?,
                allocations
                    .checked_add(next_allocations)
                    .ok_or(TypedStorageBuildError::Invariant)?,
            ))
        },
    )
}
