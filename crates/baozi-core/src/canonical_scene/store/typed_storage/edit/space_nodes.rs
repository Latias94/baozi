//! Source-bound coordinate conversion of authored node transforms.

use baozi_operation::{CapacityPlan, StorePlanError};

use crate::space_conversion::{NumericConversionError, SpaceConversion};

use super::super::build::{
    TypedStorageBuildControl, TypedStorageBuildError, allocate, append, append_bytes,
    backing_bytes, finish,
};
use super::super::node::build::NodeStorageShape;
use super::super::{NodeStorage, StoredNode};

#[cfg(test)]
mod tests;

#[derive(Debug)]
pub(in crate::canonical_scene::store) enum NodeSpacePlanError<E> {
    Control(E),
    Numeric {
        node: usize,
        source: NumericConversionError,
    },
    Plan(StorePlanError),
}

#[derive(Clone, Copy)]
pub(in crate::canonical_scene::store) struct NodeSpacePlan<'a> {
    source: &'a NodeStorage,
    conversion: SpaceConversion,
    shape: NodeStorageShape,
    changes_storage: bool,
}

impl<'a> NodeSpacePlan<'a> {
    pub(in crate::canonical_scene::store) fn try_new<C: TypedStorageBuildControl>(
        source: &'a NodeStorage,
        conversion: SpaceConversion,
        control: &mut C,
    ) -> Result<Self, NodeSpacePlanError<C::Error>> {
        let shape = NodeStorageShape::for_storage(source).map_err(NodeSpacePlanError::Plan)?;
        let mut changes_storage = false;
        for (index, node) in source.nodes.iter().enumerate() {
            let authored = node.transform;
            let changed = control
                .run_unit(|| {
                    conversion
                        .authored_transform(authored)
                        .map(|converted| !authored.has_same_authored_bits(converted))
                })
                .map_err(NodeSpacePlanError::Control)?
                .map_err(|source| NodeSpacePlanError::Numeric {
                    node: index,
                    source,
                })?;
            changes_storage |= changed;
        }
        Ok(Self {
            source,
            conversion,
            shape,
            changes_storage,
        })
    }

    pub(in crate::canonical_scene::store) fn capacities(self) -> [CapacityPlan; 3] {
        self.shape.capacities()
    }

    pub(in crate::canonical_scene::store) const fn changes_storage(self) -> bool {
        self.changes_storage
    }

    pub(in crate::canonical_scene::store) fn name_bytes(self) -> usize {
        self.shape.name_bytes()
    }

    pub(in crate::canonical_scene::store) fn materialize<C: TypedStorageBuildControl>(
        self,
        control: &mut C,
    ) -> Result<(NodeStorage, u64), TypedStorageBuildError<C::Error>> {
        let [node_capacity, child_capacity, name_capacity] = self.capacities();
        let mut nodes = allocate(node_capacity)?;
        let mut children = allocate(child_capacity)?;
        let mut names = allocate(name_capacity)?;
        for &row in &self.source.nodes {
            if nodes.len() >= node_capacity.desired_capacity() || nodes.len() == nodes.capacity() {
                return Err(TypedStorageBuildError::Invariant);
            }
            control
                .run_unit(|| {
                    let transform = self
                        .conversion
                        .authored_transform(row.transform)
                        .map_err(|_| TypedStorageBuildError::Invariant)?;
                    nodes.push(StoredNode { transform, ..row });
                    Ok(())
                })
                .map_err(TypedStorageBuildError::Control)??;
        }
        append(
            &mut children,
            child_capacity,
            &self.source.children,
            control,
        )?;
        append_bytes(&mut names, name_capacity, &self.source.names, control)?;
        let bytes = backing_bytes([
            finish(&nodes, node_capacity)?,
            finish(&children, child_capacity)?,
            finish(&names, name_capacity)?,
        ])?;
        Ok((
            NodeStorage {
                nodes,
                root_count: self.source.source_root_count(),
                children,
                names,
            },
            bytes,
        ))
    }
}
