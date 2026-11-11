//! Fixed storage capacities and writes from the original compiled forest.

use baozi_operation::{CapacityPlan, StorePlanError};

use crate::canonical_scene::store::production::Presence;
use crate::canonical_scene::store::typed_storage::build::{
    TypedStorageBuildControl, TypedStorageBuildError, allocate, append_name, backing_totals,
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
use super::construction::NodeConstruction;

#[derive(Debug, thiserror::Error)]
pub(in crate::canonical_scene::store) enum NodeStorageBuildError<E> {
    #[error(transparent)]
    Node(#[from] NodeAuthoringSemanticError),
    #[error(transparent)]
    Spatial(#[from] SpatialAuthoringSemanticError),
    #[error(transparent)]
    Storage(#[from] TypedStorageBuildError<E>),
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

impl<R> NodeConstruction<'_, R> {
    /// The enclosing retained lane admits the capacities before entering this writer.
    /// Borrowing keeps the actual node map alive for geometry, animation, and profile.
    pub(in crate::canonical_scene::store) fn build<C: TypedStorageBuildControl>(
        &self,
        spatial: &SpatialStorage,
        mut control: C,
    ) -> Result<(NodeStorage, u64, u64), NodeStorageBuildError<C::Error>> {
        let shape = self.shape;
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
                children: TableRange::new(0, self.source_root_count() as usize),
                transform: StoredTransform::Synthetic,
                name: None,
                camera: None,
                light: None,
            },
            &mut control,
        )?;
        for &local in self.canonical_order() {
            let child = self
                .canonical_index_by_local()
                .get(local)
                .copied()
                .ok_or(TypedStorageBuildError::Invariant)?;
            push(
                &mut storage.children,
                shape.children,
                StoredNodeIndex(child),
                &mut control,
            )?;
        }
        let mut child_offset = self.source_root_count() as usize;
        for &local in self.canonical_order() {
            let source = self
                .input
                .nodes()
                .get(local)
                .copied()
                .ok_or(TypedStorageBuildError::Invariant)?;
            let child_count = self
                .child_count_by_local(local)
                .ok_or(TypedStorageBuildError::Invariant)? as usize;
            if storage.nodes.len() >= shape.nodes.desired_capacity()
                || storage.nodes.len() == storage.nodes.capacity()
            {
                return Err(TypedStorageBuildError::Invariant.into());
            }
            // Content and public reference checks happen before projecting away `local`.
            // The original closed transform copies directly in this same bounded row action.
            control
                .run_unit(|| -> Result<(), NodeStorageBuildError<C::Error>> {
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
                        children: TableRange::new(child_offset, child_count),
                        transform: StoredTransform::from_authored(source.authored_transform()),
                        name,
                        camera,
                        light,
                    });
                    Ok(())
                })
                .map_err(TypedStorageBuildError::Control)??;
            append_name(&mut storage.names, shape.names, source.name(), &mut control)?;
            child_offset = child_offset
                .checked_add(child_count)
                .ok_or(TypedStorageBuildError::Invariant)?;
        }
        if child_offset != storage.children.len() {
            return Err(TypedStorageBuildError::Invariant.into());
        }
        let (bytes, allocations) = backing_totals([
            finish(&storage.nodes, shape.nodes)?,
            finish(&storage.children, shape.children)?,
            finish(&storage.names, shape.names)?,
        ])?;
        Ok((storage, bytes, allocations))
    }
}
