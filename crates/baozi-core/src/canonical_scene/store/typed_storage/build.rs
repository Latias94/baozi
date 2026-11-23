//! Capacity-qualified builders called only inside central retained admission.

use baozi_operation::__retained_store_integration::authority::StoreOutputStorageBuildError;
use baozi_operation::{CapacityPlan, CapacityPlanError, StorePlanError, StoreRuntimeError};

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

impl<D> From<TypedStorageBuildError<StoreRuntimeError<D>>> for StoreRuntimeError<D> {
    #[cold]
    fn from(error: TypedStorageBuildError<StoreRuntimeError<D>>) -> Self {
        match error {
            TypedStorageBuildError::AllocationFailed => Self::BatchAllocationFailed,
            TypedStorageBuildError::Capacity(cause) => Self::Plan(cause.into()),
            TypedStorageBuildError::Invariant => Self::ConstructionInvariantUnverified,
            TypedStorageBuildError::Control(cause) => cause,
        }
    }
}

impl<R: Copy, D> From<TypedStorageBuildError<StoreRuntimeError<D>>>
    for StoreOutputStorageBuildError<R, D>
{
    fn from(error: TypedStorageBuildError<StoreRuntimeError<D>>) -> Self {
        Self::Runtime(error.into())
    }
}

pub(in crate::canonical_scene::store) type BuildResult<T, E> = Result<T, TypedStorageBuildError<E>>;

pub(super) const BYTE_COPY_CHUNK_BYTES: usize = baozi_operation::MAX_GEOMETRY_ACTIONS_BETWEEN_POLLS;

/// Action-scoped work adapter; admission and counters stay in operation.
pub(in crate::canonical_scene::store) trait TypedStorageBuildControl {
    type Error;
    fn run_unit<R>(&mut self, action: impl FnOnce() -> R) -> Result<R, Self::Error>;
    fn run_string_units<R>(
        &mut self,
        bytes: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error>;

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

    fn run_string_units<R>(
        &mut self,
        bytes: u16,
        action: impl FnOnce() -> R,
    ) -> Result<R, Self::Error> {
        C::run_string_units(self, bytes, action)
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
    let count = usize::try_from(count).map_err(|_| StorePlanError::SizeOverflow)?;
    CapacityPlan::for_exact_type::<T>(count).map_err(StorePlanError::Capacity)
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
    if values.len() >= plan.desired_capacity() {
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

/// Copies opaque bytes with byte-based work and bounded cancellation checkpoints.
pub(super) fn append_bytes<C: TypedStorageBuildControl>(
    values: &mut Vec<u8>,
    plan: CapacityPlan,
    source: &[u8],
    unit: &mut C,
) -> BuildResult<TableRange<u8>, C::Error> {
    let start = values.len();
    for chunk in source.chunks(BYTE_COPY_CHUNK_BYTES) {
        let end = values
            .len()
            .checked_add(chunk.len())
            .ok_or(TypedStorageBuildError::Invariant)?;
        if end > plan.desired_capacity() || end > values.capacity() {
            return Err(TypedStorageBuildError::Invariant);
        }
        unit.run_string_units(chunk.len() as u16, || values.extend_from_slice(chunk))
            .map_err(TypedStorageBuildError::Control)?;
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
    append_bytes(text, plan, name.as_bytes(), unit).map(|range| Some(TextRange(range)))
}

pub(in crate::canonical_scene::store) fn finish<T, E>(
    values: &Vec<T>,
    plan: CapacityPlan,
) -> BuildResult<u64, E> {
    if values.len() != plan.desired_capacity() {
        return Err(TypedStorageBuildError::Invariant);
    }
    let bytes = values
        .capacity()
        .checked_mul(std::mem::size_of::<T>())
        .ok_or(TypedStorageBuildError::Invariant)?;
    u64::try_from(bytes).map_err(|_| TypedStorageBuildError::Invariant)
}

/// Sums qualified backing bytes; Operation admits any separately allocated owner header.
pub(in crate::canonical_scene::store) fn backing_bytes<E, const N: usize>(
    capacities: [u64; N],
) -> BuildResult<u64, E> {
    capacities.into_iter().try_fold(0_u64, |bytes, next_bytes| {
        bytes
            .checked_add(next_bytes)
            .ok_or(TypedStorageBuildError::Invariant)
    })
}

/// In-place heapsort keeps sparse normalization fallible, cancellable and allocation-free.
/// Keys are fixed-size numeric values.
/// Key extraction must take bounded work independent of payload size.
pub(super) fn sort_rows<T, K: Ord, C: TypedStorageBuildControl>(
    rows: &mut [T],
    key: impl Fn(&T) -> K,
    control: &mut C,
) -> BuildResult<(), C::Error> {
    fn repair_cost(end: usize) -> u16 {
        // A nonempty usize-sized heap has at most 31/63 edges on 32/64-bit targets.
        // Charge two numeric comparisons and one descriptor swap per level, plus the
        // extraction swap: 3 * floor(log2(end)) + 1, at most 190 credits on 64-bit.
        3 * (usize::BITS - end.leading_zeros() - 1) as u16 + 1
    }

    fn sift<T, K: Ord>(rows: &mut [T], mut root: usize, end: usize, key: &impl Fn(&T) -> K) {
        while root < end / 2 {
            let mut child = root * 2 + 1;
            if child + 1 < end && key(&rows[child]) < key(&rows[child + 1]) {
                child += 1;
            }
            if key(&rows[root]) >= key(&rows[child]) {
                break;
            }
            rows.swap(root, child);
            root = child;
        }
    }

    let length = rows.len();
    if length <= 1 {
        return Ok(());
    }
    let max_cost = repair_cost(length);
    for start in (0..length / 2).rev() {
        control
            .run_bounded_unit(max_cost, || sift(rows, start, length, &key))
            .map_err(TypedStorageBuildError::Control)?;
    }
    for end in (1..length).rev() {
        control
            .run_bounded_unit(repair_cost(end), || {
                rows.swap(0, end);
                sift(rows, 0, end, &key);
            })
            .map_err(TypedStorageBuildError::Control)?;
    }
    Ok(())
}
