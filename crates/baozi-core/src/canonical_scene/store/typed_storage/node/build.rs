//! Numeric node capacities and direct writes into the final local-order forest.

use baozi_operation::{CapacityPlan, StorePlanError};

use crate::canonical_scene::store::production::input::{NodeAuthoringBatch, Presence};
use crate::canonical_scene::store::typed_storage::build::{
    TypedStorageBuildControl, TypedStorageBuildError, allocate, append_name, backing_bytes,
    capacity, count_work, finish, push,
};
use crate::canonical_scene::store::typed_storage::spatial::{
    SpatialAuthoringSemanticError, SpatialStorage,
};
use crate::canonical_scene::store::typed_storage::{
    NodeStorage, StoredNode, StoredNodeIndex, StoredTransform, TableRange, TextRange,
};
use crate::entity::validate_entity_name_str;

use super::NodeAuthoringSemanticError;

pub(in crate::canonical_scene::store) use super::measure::measure_nodes;

#[derive(Debug, thiserror::Error)]
pub(in crate::canonical_scene::store) enum NodeStorageBuildError<E> {
    #[error(transparent)]
    Node(#[from] NodeAuthoringSemanticError),
    #[error(transparent)]
    Spatial(#[from] SpatialAuthoringSemanticError),
    #[error(transparent)]
    Storage(#[from] TypedStorageBuildError<E>),
}

/// Numeric admission facts, without an input borrow or graph-validation authority.
#[derive(Debug, Clone, Copy)]
pub(in crate::canonical_scene::store) struct NodeBuildShape {
    pub(super) storage: NodeStorageShape,
    pub(super) source_root_count: u32,
    pub(super) reference_count: u64,
    pub(super) semantic_cells: u64,
    pub(super) canonical_bytes: u64,
    pub(super) build_work: u64,
}

impl NodeBuildShape {
    pub(in crate::canonical_scene::store) fn canonical_node_count(&self) -> u64 {
        self.storage.nodes.desired_capacity() as u64
    }

    pub(in crate::canonical_scene::store) fn authored_node_count(&self) -> usize {
        self.storage.children.desired_capacity()
    }

    pub(in crate::canonical_scene::store) const fn source_root_count(&self) -> u32 {
        self.source_root_count
    }

    /// Includes synthetic-root/parent edges and camera/light attachment targets.
    pub(in crate::canonical_scene::store) const fn reference_count(&self) -> u64 {
        self.reference_count
    }

    pub(in crate::canonical_scene::store) const fn edge_count(&self) -> u64 {
        self.reference_count
    }

    /// Transform scalars plus the spatial attachment contribution 2N + A.
    pub(in crate::canonical_scene::store) const fn semantic_cell_count(&self) -> u64 {
        self.semantic_cells
    }

    pub(in crate::canonical_scene::store) const fn canonical_bytes(&self) -> u64 {
        self.canonical_bytes
    }

    pub(in crate::canonical_scene::store) const fn scratch_bytes(&self) -> u64 {
        0
    }

    pub(in crate::canonical_scene::store) const fn storage_shape(&self) -> NodeStorageShape {
        self.storage
    }

    /// Actual row, count, prefix, sentinel, placement, slot-check, and text-copy actions.
    pub(in crate::canonical_scene::store) const fn build_work(&self) -> u64 {
        self.build_work
    }
}

/// Numeric capacity facts shared with source-bound Space conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) struct NodeStorageShape {
    nodes: CapacityPlan,
    children: CapacityPlan,
    names: CapacityPlan,
}

impl NodeStorageShape {
    pub(in crate::canonical_scene::store) fn for_shape(
        canonical_nodes: u64,
        children: u64,
        name_bytes: u64,
    ) -> Result<Self, StorePlanError> {
        if canonical_nodes.checked_sub(1) != Some(children) {
            return Err(StorePlanError::InvalidStorageShape);
        }
        Ok(Self {
            nodes: capacity::<StoredNode>(canonical_nodes)?,
            children: capacity::<StoredNodeIndex>(children)?,
            names: capacity::<u8>(name_bytes)?,
        })
    }

    pub(in crate::canonical_scene::store) fn for_storage(
        source: &NodeStorage,
    ) -> Result<Self, StorePlanError> {
        Self::for_shape(
            u64::try_from(source.nodes.len()).map_err(|_| StorePlanError::SizeOverflow)?,
            u64::try_from(source.children.len()).map_err(|_| StorePlanError::SizeOverflow)?,
            u64::try_from(source.names.len()).map_err(|_| StorePlanError::SizeOverflow)?,
        )
    }

    pub(in crate::canonical_scene::store) const fn capacities(self) -> [CapacityPlan; 3] {
        [self.nodes, self.children, self.names]
    }

    pub(in crate::canonical_scene::store) fn name_bytes(self) -> usize {
        self.names.desired_capacity()
    }

    /// Synthetic row, authored rows, child indices, and actual name-byte copies.
    pub(in crate::canonical_scene::store) fn work(self) -> Result<u64, StorePlanError> {
        count_work(self.capacities())
    }

    pub(in crate::canonical_scene::store) fn canonical_bytes(self) -> Result<u64, StorePlanError> {
        [
            (self.nodes, std::mem::size_of::<StoredNode>()),
            (self.children, std::mem::size_of::<StoredNodeIndex>()),
            (self.names, std::mem::size_of::<u8>()),
        ]
        .into_iter()
        .try_fold(
            std::mem::size_of::<NodeStorage>() as u64,
            |sum, (plan, width)| {
                u64::try_from(plan.desired_capacity())
                    .ok()
                    .and_then(|count| count.checked_mul(width as u64))
                    .and_then(|bytes| sum.checked_add(bytes))
                    .ok_or(StorePlanError::SizeOverflow)
            },
        )
    }
}

/// Called immediately after measurement of the same immutable batch inside retain_nodes.
/// The shape admits capacities; actual rows, targets, and adjacency are checked at their writes.
pub(in crate::canonical_scene::store) fn build_nodes<C: TypedStorageBuildControl>(
    input: NodeAuthoringBatch<'_>,
    measured: NodeBuildShape,
    spatial: &SpatialStorage,
    mut control: C,
) -> Result<(NodeStorage, u64), NodeStorageBuildError<C::Error>> {
    let nodes = input.nodes();
    let Presence::Present(roots) = input.roots() else {
        return Err(NodeAuthoringSemanticError::RootsAbsent.into());
    };
    let shape = measured.storage_shape();
    if nodes.len() != measured.authored_node_count()
        || nodes.len().checked_add(1) != Some(shape.nodes.desired_capacity())
        || u32::try_from(roots.len()).ok() != Some(measured.source_root_count())
    {
        return Err(TypedStorageBuildError::Invariant.into());
    }
    let camera_count =
        u32::try_from(spatial.cameras.len()).map_err(|_| TypedStorageBuildError::Invariant)?;
    let light_count =
        u32::try_from(spatial.lights.len()).map_err(|_| TypedStorageBuildError::Invariant)?;
    let mut storage = NodeStorage {
        nodes: allocate(shape.nodes)?,
        children: allocate(shape.children)?,
        names: allocate(shape.names)?,
    };
    push(
        &mut storage.nodes,
        shape.nodes,
        StoredNode {
            children: TableRange::new(0, roots.len()),
            transform: StoredTransform::Synthetic,
            name: None,
            camera: None,
            light: None,
        },
        &mut control,
    )?;
    for (local, source) in nodes.iter().copied().enumerate() {
        if storage.nodes.len() >= shape.nodes.desired_capacity()
            || storage.nodes.len() == storage.nodes.capacity()
        {
            return Err(TypedStorageBuildError::Invariant.into());
        }
        control
            .run_unit(|| -> Result<(), NodeStorageBuildError<C::Error>> {
                if let Presence::Present(parent) = source.parent() {
                    let parent_local = usize::try_from(parent.node().index())
                        .map_err(|_| TypedStorageBuildError::Invariant)?;
                    if parent_local >= nodes.len() {
                        return Err(NodeAuthoringSemanticError::ParentOutOfRange {
                            node: local,
                            parent: parent.node().index(),
                            node_count: nodes.len(),
                        }
                        .into());
                    }
                    if parent_local == local {
                        return Err(NodeAuthoringSemanticError::SelfParent { node: local }.into());
                    }
                }
                let name = match source.name() {
                    Presence::Absent => None,
                    Presence::Present(name) => {
                        validate_entity_name_str(name).map_err(|cause| {
                            NodeAuthoringSemanticError::InvalidName { node: local, cause }
                        })?;
                        Some(TextRange(TableRange::new(storage.names.len(), name.len())))
                    }
                };
                let camera = match source.camera() {
                    Presence::Absent => None,
                    Presence::Present(camera) => {
                        if camera.index() >= camera_count {
                            return Err(SpatialAuthoringSemanticError::CameraOutOfRange {
                                node: local,
                                camera: camera.index(),
                                camera_count,
                            }
                            .into());
                        }
                        Some(camera.index())
                    }
                };
                let light = match source.light() {
                    Presence::Absent => None,
                    Presence::Present(light) => {
                        if light.index() >= light_count {
                            return Err(SpatialAuthoringSemanticError::LightOutOfRange {
                                node: local,
                                light: light.index(),
                                light_count,
                            }
                            .into());
                        }
                        Some(light.index())
                    }
                };
                storage.nodes.push(StoredNode {
                    children: TableRange::new(0, 0),
                    transform: StoredTransform::from_authored(source.authored_transform()),
                    name,
                    camera,
                    light,
                });
                Ok(())
            })
            .map_err(TypedStorageBuildError::Control)??;
        append_name(&mut storage.names, shape.names, source.name(), &mut control)?;
    }

    // Synthetic zero cannot be an authored child and is the private unfilled-slot sentinel.
    while storage.children.len() < shape.children.desired_capacity() {
        push(
            &mut storage.children,
            shape.children,
            StoredNodeIndex(0),
            &mut control,
        )?;
    }
    for (root_index, &root) in roots.iter().enumerate() {
        control
            .run_unit(|| -> Result<(), NodeStorageBuildError<C::Error>> {
                let local =
                    usize::try_from(root.index()).map_err(|_| TypedStorageBuildError::Invariant)?;
                let source =
                    nodes
                        .get(local)
                        .ok_or(NodeAuthoringSemanticError::RootOutOfRange {
                            root_index,
                            root: root.index(),
                            node_count: nodes.len(),
                        })?;
                let stored = stored_index(local, nodes.len())?;
                let row = storage
                    .nodes
                    .get_mut(stored)
                    .ok_or(TypedStorageBuildError::Invariant)?;
                // Before prefixing, the final range's start field records explicit root membership.
                if row.children.start() != 0 {
                    return Err(NodeAuthoringSemanticError::DuplicateRoot {
                        root: root.index(),
                        duplicate_index: root_index,
                    }
                    .into());
                }
                if let Presence::Present(parent) = source.parent() {
                    return Err(NodeAuthoringSemanticError::RootHasParent {
                        root: local,
                        parent: parent.node().index(),
                    }
                    .into());
                }
                row.children = TableRange::new(1, row.children.len());
                *storage
                    .children
                    .get_mut(root_index)
                    .ok_or(TypedStorageBuildError::Invariant)? = StoredNodeIndex(
                    u32::try_from(stored).map_err(|_| TypedStorageBuildError::Invariant)?,
                );
                Ok(())
            })
            .map_err(TypedStorageBuildError::Control)??;
    }
    for (local, source) in nodes.iter().copied().enumerate() {
        control
            .run_unit(|| -> Result<(), NodeStorageBuildError<C::Error>> {
                match source.parent() {
                    Presence::Absent => {
                        let row = storage
                            .nodes
                            .get(stored_index(local, nodes.len())?)
                            .ok_or(TypedStorageBuildError::Invariant)?;
                        if row.children.start() == 0 {
                            return Err(
                                NodeAuthoringSemanticError::MissingRoot { node: local }.into()
                            );
                        }
                    }
                    Presence::Present(parent) => {
                        let parent_local = usize::try_from(parent.node().index())
                            .map_err(|_| TypedStorageBuildError::Invariant)?;
                        let row = storage
                            .nodes
                            .get_mut(stored_index(parent_local, nodes.len())?)
                            .ok_or(TypedStorageBuildError::Invariant)?;
                        let count = row
                            .children
                            .len()
                            .checked_add(1)
                            .ok_or(TypedStorageBuildError::Invariant)?;
                        row.children = TableRange::new(row.children.start(), count);
                    }
                }
                Ok(())
            })
            .map_err(TypedStorageBuildError::Control)??;
    }
    let mut offset = 0_usize;
    let child_slots = storage.children.len();
    for row in &mut storage.nodes {
        control
            .run_unit(|| -> Result<(), TypedStorageBuildError<C::Error>> {
                let end = offset
                    .checked_add(row.children.len())
                    .ok_or(TypedStorageBuildError::Invariant)?;
                if end > child_slots {
                    return Err(TypedStorageBuildError::Invariant);
                }
                row.children = TableRange::new(offset, row.children.len());
                offset = end;
                Ok(())
            })
            .map_err(TypedStorageBuildError::Control)??;
    }
    if offset != storage.children.len() {
        return Err(TypedStorageBuildError::Invariant.into());
    }
    for (local, source) in nodes.iter().copied().enumerate() {
        control
            .run_unit(|| -> Result<(), NodeStorageBuildError<C::Error>> {
                let Presence::Present(parent) = source.parent() else {
                    return Ok(());
                };
                let parent_local = usize::try_from(parent.node().index())
                    .map_err(|_| TypedStorageBuildError::Invariant)?;
                let range = storage
                    .nodes
                    .get(stored_index(parent_local, nodes.len())?)
                    .ok_or(TypedStorageBuildError::Invariant)?
                    .children;
                let child_count =
                    u32::try_from(range.len()).map_err(|_| TypedStorageBuildError::Invariant)?;
                let node = u32::try_from(local).map_err(|_| TypedStorageBuildError::Invariant)?;
                let ordinal = parent.child_ordinal();
                if ordinal >= child_count {
                    return Err(NodeAuthoringSemanticError::ChildOrdinalOutOfRange {
                        node,
                        parent: parent.node().index(),
                        ordinal,
                        child_count,
                    }
                    .into());
                }
                let slot = range
                    .start()
                    .checked_add(
                        usize::try_from(ordinal).map_err(|_| TypedStorageBuildError::Invariant)?,
                    )
                    .ok_or(TypedStorageBuildError::Invariant)?;
                let assigned = storage
                    .children
                    .get_mut(slot)
                    .ok_or(TypedStorageBuildError::Invariant)?;
                if assigned.0 != 0 {
                    return Err(NodeAuthoringSemanticError::DuplicateChildOrdinal {
                        parent: parent.node().index(),
                        ordinal,
                        first: assigned
                            .0
                            .checked_sub(1)
                            .ok_or(TypedStorageBuildError::Invariant)?,
                        duplicate: node,
                    }
                    .into());
                }
                *assigned = StoredNodeIndex(
                    u32::try_from(stored_index(local, nodes.len())?)
                        .map_err(|_| TypedStorageBuildError::Invariant)?,
                );
                Ok(())
            })
            .map_err(TypedStorageBuildError::Control)??;
    }
    // Exactly R distinct root slots and N-R distinct ordinal slots fill the N-slot
    // partition. Range and duplicate checks occur at those writes; no replay is needed.
    let bytes = backing_bytes([
        finish(&storage.nodes, shape.nodes)?,
        finish(&storage.children, shape.children)?,
        finish(&storage.names, shape.names)?,
    ])?;
    Ok((storage, bytes))
}

fn stored_index<E>(
    local: usize,
    authored_count: usize,
) -> Result<usize, TypedStorageBuildError<E>> {
    if local >= authored_count {
        return Err(TypedStorageBuildError::Invariant);
    }
    local
        .checked_add(1)
        .ok_or(TypedStorageBuildError::Invariant)
}
