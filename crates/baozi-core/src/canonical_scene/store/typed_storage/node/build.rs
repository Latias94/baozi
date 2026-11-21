//! Checked node capacities and construction of the final local-order forest.

use baozi_operation::{CapacityPlan, StorePlanError};

use crate::canonical_scene::store::production::input::{NodeAuthoringNode, NodeLocalId, Presence};
use crate::canonical_scene::store::typed_storage::build::{
    TypedStorageBuildControl, TypedStorageBuildError, allocate, append_name, backing_bytes,
    capacity, finish, push,
};
use crate::canonical_scene::store::typed_storage::spatial::{
    SpatialAuthoringSemanticError, SpatialStorage,
};
use crate::canonical_scene::store::typed_storage::{
    NodeStorage, StoredNode, StoredNodeIndex, StoredTransform, TableRange, TextRange,
};
use crate::entity::validate_entity_name_str;

use super::measure::{check_limit, local_index, overflow};
use super::{NodeAuthoringLimit, NodeAuthoringSemanticError};

pub(in crate::canonical_scene::store) use super::measure::{NodeConstruction, measure_nodes};

#[derive(Debug, thiserror::Error)]
pub(in crate::canonical_scene::store) enum NodeStorageBuildError<E> {
    #[error(transparent)]
    Node(#[from] NodeAuthoringSemanticError),
    #[error(transparent)]
    Spatial(#[from] SpatialAuthoringSemanticError),
    #[error(transparent)]
    Storage(#[from] TypedStorageBuildError<E>),
}

// Until ranges are assigned, an authored row's start stores its visit state or resolved depth.
const UNSEEN: usize = 0;
const VISITING: usize = 1;
const ROOT_DEPTH: usize = 2;

enum ParentStep {
    Parent(usize),
    Resolved(usize),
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
}

impl NodeConstruction<'_> {
    pub(in crate::canonical_scene::store) fn build<C: TypedStorageBuildControl>(
        &self,
        spatial: &SpatialStorage,
        mut control: C,
    ) -> Result<(NodeStorage, u64), NodeStorageBuildError<C::Error>> {
        let (nodes, roots) = self.source();
        let shape = self.storage_shape();
        let mut rows = allocate(shape.nodes)?;
        push(
            &mut rows,
            shape.nodes,
            StoredNode {
                children: TableRange::new(0, self.source_root_count()),
                parent: StoredNodeIndex(0),
                transform: StoredTransform::Synthetic,
                name: None,
                camera: None,
                light: None,
            },
            &mut control,
        )?;
        for source in nodes {
            push(
                &mut rows,
                shape.nodes,
                StoredNode {
                    children: TableRange::new(UNSEEN, 0),
                    // Measurement checked that each supplied parent is an authored row.
                    parent: StoredNodeIndex(match source.parent() {
                        Presence::Absent => 0,
                        Presence::Present(parent) => parent.node().index() + 1,
                    }),
                    transform: StoredTransform::from_authored(source.authored_transform()),
                    name: None,
                    camera: None,
                    light: None,
                },
                &mut control,
            )?;
        }
        let mut children = allocate(shape.children)?;
        build_graph(
            &mut rows[1..],
            roots,
            &mut children,
            self.maximum_depth(),
            &mut control,
        )?;

        let camera_count =
            u32::try_from(spatial.cameras.len()).map_err(|_| TypedStorageBuildError::Invariant)?;
        let light_count =
            u32::try_from(spatial.lights.len()).map_err(|_| TypedStorageBuildError::Invariant)?;
        let mut storage = NodeStorage {
            nodes: rows,
            children,
            names: allocate(shape.names)?,
        };
        let child_slots = shape.children.desired_capacity();
        let mut offset = self.source_root_count();
        for (local, source) in nodes.iter().copied().enumerate() {
            control
                .run_unit(|| -> Result<(), NodeStorageBuildError<C::Error>> {
                    let row = &mut storage.nodes[local + 1];
                    let end = offset
                        .checked_add(row.children.len())
                        .ok_or(TypedStorageBuildError::Invariant)?;
                    if end > child_slots {
                        return Err(TypedStorageBuildError::Invariant.into());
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
                    row.children.start = offset;
                    row.name = name;
                    row.camera = camera;
                    row.light = light;
                    offset = end;
                    Ok(())
                })
                .map_err(TypedStorageBuildError::Control)??;
            append_name(&mut storage.names, shape.names, source.name(), &mut control)?;
        }
        if offset != child_slots {
            return Err(TypedStorageBuildError::Invariant.into());
        }

        if storage.children.len() < child_slots {
            write_children(&mut storage, nodes, shape.children, &mut control)?;
        }
        let bytes = backing_bytes([
            finish(&storage.nodes, shape.nodes)?,
            finish(&storage.children, shape.children)?,
            finish(&storage.names, shape.names)?,
        ])?;
        Ok((storage, bytes))
    }
}

fn write_children<C: TypedStorageBuildControl>(
    storage: &mut NodeStorage,
    nodes: &[NodeAuthoringNode<'_>],
    capacity: CapacityPlan,
    control: &mut C,
) -> Result<(), NodeStorageBuildError<C::Error>> {
    let child_slots = capacity.desired_capacity();
    while storage.children.len() < child_slots {
        push(&mut storage.children, capacity, StoredNodeIndex(0), control)?;
    }
    for (local, source) in nodes.iter().copied().enumerate() {
        control
            .run_unit(|| -> Result<(), NodeStorageBuildError<C::Error>> {
                let Presence::Present(parent) = source.parent() else {
                    return Ok(());
                };
                let stored_parent = parent.node().index() as usize + 1;
                let range = storage
                    .nodes
                    .get(stored_parent)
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
                *assigned = StoredNodeIndex(node + 1);
                Ok(())
            })
            .map_err(TypedStorageBuildError::Control)??;
    }
    Ok(())
}

fn build_graph<C: TypedStorageBuildControl>(
    rows: &mut [StoredNode],
    roots: &[NodeLocalId],
    children: &mut Vec<StoredNodeIndex>,
    maximum_depth: u64,
    control: &mut C,
) -> Result<(), NodeStorageBuildError<C::Error>> {
    let node_count = rows.len();
    for (root_index, &root) in roots.iter().enumerate() {
        control
            .run_unit(|| {
                let local = local_index(root)?;
                let row =
                    rows.get_mut(local)
                        .ok_or(NodeAuthoringSemanticError::RootOutOfRange {
                            root_index,
                            root: root.index(),
                            node_count,
                        })?;
                if row.children.start != UNSEEN {
                    return Err(NodeAuthoringSemanticError::DuplicateRoot {
                        root: root.index(),
                        duplicate_index: root_index,
                    });
                }
                if let Some(parent) = row.parent.authored_index() {
                    return Err(NodeAuthoringSemanticError::RootHasParent {
                        root: local,
                        parent,
                    });
                }
                check_limit(NodeAuthoringLimit::Depth, ROOT_DEPTH as u64, maximum_depth)?;
                row.children.start = ROOT_DEPTH;
                // Each accepted root claims a distinct authored row, and the final child table
                // already has backing for one entry per authored row.
                children.push(StoredNodeIndex(root.index() + 1));
                Ok(())
            })
            .map_err(TypedStorageBuildError::Control)??;
    }
    if roots.len() == node_count {
        return Ok(());
    }

    // Count edges while checking root coverage in local order, before the chain walk.
    for local in 0..node_count {
        control
            .run_unit(|| {
                match rows[local].parent.authored_index() {
                    // The sizing pass already checked the parent index. Each authored row
                    // contributes at most one edge, so its parent's count fits in usize.
                    Some(parent) => {
                        rows[parent as usize].children.count += 1;
                    }
                    None if rows[local].children.start != ROOT_DEPTH => {
                        return Err(NodeAuthoringSemanticError::MissingRoot { node: local });
                    }
                    None => {}
                }
                Ok(())
            })
            .map_err(TypedStorageBuildError::Control)??;
    }

    for start in 0..node_count {
        let mut cursor = start;
        let mut chain_length = 0_usize;
        let base_depth = loop {
            let step = control
                .run_unit(|| {
                    let state = &mut rows[cursor].children.start;
                    match *state {
                        UNSEEN => {
                            *state = VISITING;
                            chain_length += 1;
                            required_parent(rows[cursor].parent, cursor).map(ParentStep::Parent)
                        }
                        VISITING => Err(NodeAuthoringSemanticError::Cycle { node: cursor }),
                        depth => Ok(ParentStep::Resolved(depth)),
                    }
                })
                .map_err(TypedStorageBuildError::Control)??;
            match step {
                ParentStep::Parent(parent) => cursor = parent,
                ParentStep::Resolved(depth) => break depth,
            }
        };
        if chain_length == 0 {
            continue;
        }
        let mut depth = base_depth
            .checked_add(chain_length)
            .ok_or(overflow("node depth"))?;
        check_limit(NodeAuthoringLimit::Depth, depth as u64, maximum_depth)?;

        // Resolve every newly visited row once along the same chain without a path stack.
        cursor = start;
        while chain_length != 0 {
            cursor = control
                .run_unit(|| {
                    rows[cursor].children.start = depth;
                    depth -= 1;
                    chain_length -= 1;
                    required_parent(rows[cursor].parent, cursor)
                })
                .map_err(TypedStorageBuildError::Control)??;
        }
    }
    Ok(())
}

fn required_parent(
    parent: StoredNodeIndex,
    local: usize,
) -> Result<usize, NodeAuthoringSemanticError> {
    parent
        .authored_index()
        .map(|index| index as usize)
        .ok_or(NodeAuthoringSemanticError::MissingRoot { node: local })
}
