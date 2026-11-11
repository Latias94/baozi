//! Capacity-qualified builders called only inside central retained admission.

use baozi_operation::{CapacityPlan, CapacityPlanError, StorePlanError};

use crate::canonical_scene::store::production::{Presence, ValidatedNodeBatch};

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

#[derive(Clone, Copy)]
pub(in crate::canonical_scene::store) struct NodeStoragePlan {
    nodes: CapacityPlan,
    children: CapacityPlan,
    names: CapacityPlan,
}

impl NodeStoragePlan {
    /// Initialized header, node rows, child indices, and name bytes for the target ABI.
    /// Inline Matrix/TRS variants occupy the same row; retained-owner overhead and spare
    /// allocation capacity are admitted separately.
    pub(in crate::canonical_scene::store) fn canonical_bytes_for_shape(
        canonical_nodes: u64,
        children: u64,
        name_bytes: u64,
    ) -> Result<u64, StorePlanError> {
        if canonical_nodes.checked_sub(1) != Some(children) {
            return Err(StorePlanError::InvalidBlockTable);
        }
        initialized_storage_bytes::<NodeStorage, 3>([
            (canonical_nodes, std::mem::size_of::<StoredNode>()),
            (children, std::mem::size_of::<StoredNodeIndex>()),
            (name_bytes, std::mem::size_of::<u8>()),
        ])
    }

    pub(in crate::canonical_scene::store) fn canonical_bytes(self) -> Result<u64, StorePlanError> {
        Self::canonical_bytes_for_shape(
            self.nodes.desired_capacity() as u64,
            self.children.desired_capacity() as u64,
            self.names.desired_capacity() as u64,
        )
    }

    pub(in crate::canonical_scene::store) fn for_storage(
        source: &NodeStorage,
    ) -> Result<Self, StorePlanError> {
        Ok(Self {
            nodes: capacity::<StoredNode>(source.nodes.len() as u64)?,
            children: capacity::<StoredNodeIndex>(source.children.len() as u64)?,
            names: capacity::<u8>(source.names.len() as u64)?,
        })
    }

    pub(in crate::canonical_scene::store) fn new<R>(
        batch: &ValidatedNodeBatch<'_, R>,
    ) -> Result<Self, StorePlanError> {
        let plan = Self {
            nodes: capacity::<StoredNode>(batch.canonical_node_count())?,
            children: capacity::<StoredNodeIndex>(batch.authored_node_count() as u64)?,
            names: capacity::<u8>(batch.node_name_byte_count())?,
        };
        if plan.canonical_bytes()? != batch.canonical_bytes() {
            return Err(StorePlanError::InvalidBlockTable);
        }
        Ok(plan)
    }

    pub(in crate::canonical_scene::store) const fn capacities(self) -> [CapacityPlan; 3] {
        [self.nodes, self.children, self.names]
    }

    pub(in crate::canonical_scene::store) fn work(self) -> Result<u64, StorePlanError> {
        count_work(self.capacities())
    }

    pub(in crate::canonical_scene::store) fn validation_work(self) -> Result<u64, StorePlanError> {
        count_work([self.nodes, self.children])
    }

    pub(in crate::canonical_scene::store) fn name_bytes(self) -> usize {
        self.names.desired_capacity()
    }

    /// The caller must admit every capacity before invoking this builder.
    pub(in crate::canonical_scene::store) fn build<R, C: TypedStorageBuildControl>(
        self,
        batch: &ValidatedNodeBatch<'_, R>,
        mut unit: C,
    ) -> BuildResult<(NodeStorage, u64, u64), C::Error> {
        let mut storage = NodeStorage {
            transform_scalar_count: usize::try_from(
                batch
                    .matrix_scalar_count()
                    .checked_add(batch.trs_scalar_count())
                    .ok_or(TypedStorageBuildError::Invariant)?,
            )
            .map_err(|_| TypedStorageBuildError::Invariant)?,
            nodes: allocate(self.nodes)?,
            children: allocate(self.children)?,
            names: allocate(self.names)?,
        };
        push(
            &mut storage.nodes,
            self.nodes,
            StoredNode {
                children: TableRange::new(0, batch.source_root_count() as usize),
                transform: StoredTransform::Synthetic,
                name: None,
                camera: None,
                light: None,
            },
            &mut unit,
        )?;
        for &local in batch.canonical_order() {
            let child = batch
                .canonical_index_by_local()
                .get(local)
                .copied()
                .ok_or(TypedStorageBuildError::Invariant)?;
            push(
                &mut storage.children,
                self.children,
                StoredNodeIndex(child),
                &mut unit,
            )?;
        }
        let mut child_offset = batch.source_root_count() as usize;
        for &local in batch.canonical_order() {
            let source = batch
                .input()
                .nodes()
                .get(local)
                .ok_or(TypedStorageBuildError::Invariant)?;
            let name = append_name(&mut storage.names, self.names, source.name(), &mut unit)?;
            let child_count = batch
                .child_count_by_local(local)
                .ok_or(TypedStorageBuildError::Invariant)? as usize;
            let row = StoredNode {
                children: TableRange::new(child_offset, child_count),
                transform: StoredTransform::from_authored(source.authored_transform())
                    .ok_or(TypedStorageBuildError::Invariant)?,
                name,
                camera: match source.camera() {
                    Presence::Absent => None,
                    Presence::Present(id) => Some(id.index()),
                },
                light: match source.light() {
                    Presence::Absent => None,
                    Presence::Present(id) => Some(id.index()),
                },
            };
            push(&mut storage.nodes, self.nodes, row, &mut unit)?;
            child_offset = child_offset
                .checked_add(child_count)
                .ok_or(TypedStorageBuildError::Invariant)?;
        }
        if child_offset != storage.children.len() {
            return Err(TypedStorageBuildError::Invariant);
        }
        let (bytes, allocations) = backing_totals([
            finish(&storage.nodes, self.nodes)?,
            finish(&storage.children, self.children)?,
            finish(&storage.names, self.names)?,
        ])?;
        Ok((storage, bytes, allocations))
    }
}

/// Initialized bytes only; capacity qualification remains in the allocation plans.
fn initialized_storage_bytes<T, const N: usize>(
    tables: [(u64, usize); N],
) -> Result<u64, StorePlanError> {
    tables.into_iter().try_fold(
        u64::try_from(std::mem::size_of::<T>()).map_err(|_| StorePlanError::SizeOverflow)?,
        |sum, (count, size)| {
            let width = u64::try_from(size).map_err(|_| StorePlanError::SizeOverflow)?;
            count
                .checked_mul(width)
                .and_then(|bytes| sum.checked_add(bytes))
                .ok_or(StorePlanError::SizeOverflow)
        },
    )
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
