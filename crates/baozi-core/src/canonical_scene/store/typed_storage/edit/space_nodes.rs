//! Source-bound coordinate conversion of authored node transforms.

use baozi_operation::{CapacityPlan, StorePlanError};

use crate::entity::AuthoredTransform;
use crate::space_conversion::{NumericConversionError, SpaceConversion};

use super::super::build::{
    TypedStorageBuildControl, TypedStorageBuildError, allocate, append, backing_bytes, finish,
};
use super::super::node::build::NodeStorageShape;
use super::super::{NodeStorage, StoredNode, StoredTransform};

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
    Invariant,
}

#[derive(Clone, Copy)]
pub(in crate::canonical_scene::store) struct NodeSpacePlan<'a> {
    source: &'a NodeStorage,
    conversion: SpaceConversion,
    shape: NodeStorageShape,
    work: u64,
    changes_storage: bool,
}

impl<'a> NodeSpacePlan<'a> {
    pub(in crate::canonical_scene::store) fn try_new<C: TypedStorageBuildControl>(
        source: &'a NodeStorage,
        conversion: SpaceConversion,
        control: &mut C,
    ) -> Result<Self, NodeSpacePlanError<C::Error>> {
        let shape = NodeStorageShape::for_storage(source).map_err(NodeSpacePlanError::Plan)?;
        let work = shape.work().map_err(NodeSpacePlanError::Plan)?;
        let mut changes_storage = false;
        for (row, node) in source.nodes.iter().enumerate() {
            let changed = control
                .run_unit(|| {
                    if row == 0 {
                        return matches!(node.transform, StoredTransform::Synthetic)
                            .then_some(false)
                            .ok_or(NodeSpacePlanError::Invariant);
                    }
                    let authored = node
                        .transform
                        .authored()
                        .ok_or(NodeSpacePlanError::Invariant)?;
                    conversion
                        .authored_transform(authored)
                        .map(|converted| !same_transform(authored, converted))
                        .map_err(|source| NodeSpacePlanError::Numeric {
                            node: row - 1,
                            source,
                        })
                })
                .map_err(NodeSpacePlanError::Control)?;
            changes_storage |= changed?;
        }
        Ok(Self {
            source,
            conversion,
            shape,
            work,
            changes_storage,
        })
    }

    pub(in crate::canonical_scene::store) fn capacities(self) -> [CapacityPlan; 3] {
        self.shape.capacities()
    }

    pub(in crate::canonical_scene::store) const fn work(self) -> u64 {
        self.work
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
        for (index, &row) in self.source.nodes.iter().enumerate() {
            if nodes.len() >= node_capacity.desired_capacity() || nodes.len() == nodes.capacity() {
                return Err(TypedStorageBuildError::Invariant);
            }
            control
                .run_unit(|| {
                    let row = if index == 0 {
                        row
                    } else {
                        let authored = row
                            .transform
                            .authored()
                            .ok_or(TypedStorageBuildError::Invariant)?;
                        let converted = self
                            .conversion
                            .authored_transform(authored)
                            .map_err(|_| TypedStorageBuildError::Invariant)?;
                        StoredNode {
                            transform: StoredTransform::from_authored(converted),
                            ..row
                        }
                    };
                    nodes.push(row);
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
        for &byte in &self.source.names {
            if names.len() >= name_capacity.desired_capacity() || names.len() == names.capacity() {
                return Err(TypedStorageBuildError::Invariant);
            }
            control
                .run_string_unit(|| names.push(byte))
                .map_err(TypedStorageBuildError::Control)?;
        }
        let bytes = backing_bytes([
            finish(&nodes, node_capacity)?,
            finish(&children, child_capacity)?,
            finish(&names, name_capacity)?,
        ])?;
        Ok((
            NodeStorage {
                nodes,
                children,
                names,
            },
            bytes,
        ))
    }
}

fn same_transform(source: AuthoredTransform, actual: AuthoredTransform) -> bool {
    match (source.authored_matrix(), actual.authored_matrix()) {
        (Some(source), Some(actual)) => source
            .cols
            .iter()
            .flatten()
            .zip(actual.cols.iter().flatten())
            .all(|(source, actual)| source.to_bits() == actual.to_bits()),
        (None, None) => {
            let Some(source) = source.authored_trs() else {
                return false;
            };
            let Some(actual) = actual.authored_trs() else {
                return false;
            };
            [
                source.translation().x,
                source.translation().y,
                source.translation().z,
                source.rotation().x,
                source.rotation().y,
                source.rotation().z,
                source.rotation().w,
                source.scale().x,
                source.scale().y,
                source.scale().z,
            ]
            .map(f32::to_bits)
                == [
                    actual.translation().x,
                    actual.translation().y,
                    actual.translation().z,
                    actual.rotation().x,
                    actual.rotation().y,
                    actual.rotation().z,
                    actual.rotation().w,
                    actual.scale().x,
                    actual.scale().y,
                    actual.scale().z,
                ]
                .map(f32::to_bits)
        }
        _ => false,
    }
}
