//! Destination relations over actual retained geometry rows.
//!
//! Construction owns local ranges, names and complete field/topology payloads.
//! Only material targets and mesh-instance mesh/node attachments remain after those writes.

use crate::canonical_scene::store::production::input::geometry::{
    GeometryMeshInstanceAuthoring, GeometryPrimitiveAuthoring,
};

use super::super::appearance::AppearanceRows;
use super::super::validation::TypedStorageValidationControl;
use super::super::{GeometryStorage, NodeStorage};
use super::error::GeometryAuthoringSemanticError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::canonical_scene::store) enum GeometryRelationError {
    Material {
        primitive: usize,
        material: u32,
        appearance_material_count: usize,
    },
    InstanceOwner {
        instance: usize,
        owner: u32,
        node_count: usize,
    },
    InstanceMesh {
        instance: usize,
        logical_mesh: u32,
        logical_mesh_count: usize,
    },
}

impl GeometryRelationError {
    /// Recover producer coordinates only on failure. Stored node rows include the synthetic
    /// offset; synthetic targets and private corruption remain invariants.
    pub(in crate::canonical_scene::store) fn into_authoring<E>(
        self,
        primitives: &[GeometryPrimitiveAuthoring<'_, E>],
        mesh_instances: &[GeometryMeshInstanceAuthoring],
    ) -> Option<GeometryAuthoringSemanticError> {
        use GeometryAuthoringSemanticError as Error;

        Some(match self {
            Self::Material {
                primitive,
                material,
                appearance_material_count,
            } => {
                (primitives
                    .get(primitive)?
                    .material_assignment()
                    .effective()?
                    .index()
                    == material)
                    .then_some(())?;
                Error::MaterialOutOfRange {
                    primitive,
                    material,
                    appearance_material_count: u32::try_from(appearance_material_count).ok()?,
                }
            }
            Self::InstanceOwner {
                instance,
                owner,
                node_count,
            } => {
                if owner == 0 {
                    return None;
                }
                let owner = mesh_instances.get(instance)?.owner().index();
                let node_count = node_count.checked_sub(1)?;
                (owner as usize >= node_count).then_some(())?;
                Error::InstanceOwnerOutOfRange {
                    instance,
                    owner,
                    node_count,
                }
            }
            Self::InstanceMesh {
                instance,
                logical_mesh,
                logical_mesh_count,
            } => {
                (mesh_instances.get(instance)?.logical_mesh().index() == logical_mesh)
                    .then_some(())?;
                Error::InstanceMeshOutOfRange {
                    instance,
                    logical_mesh,
                    logical_mesh_count,
                }
            }
        })
    }
}

impl GeometryStorage {
    pub(in crate::canonical_scene::store) fn validate_relations<
        C: TypedStorageValidationControl,
    >(
        &self,
        control: &mut C,
        nodes: &NodeStorage,
        appearance: &AppearanceRows,
    ) -> Result<Result<bool, GeometryRelationError>, C::Error> {
        for (primitive, row) in self.primitives().iter().enumerate() {
            let result = control.run_unit(|| {
                if let Some(material) = row.material.effective()
                    && appearance.materials.get(material as usize).is_none()
                {
                    return Err(GeometryRelationError::Material {
                        primitive,
                        material,
                        appearance_material_count: appearance.materials.len(),
                    });
                }
                Ok(())
            })?;
            match result {
                Some(Ok(())) => {}
                Some(Err(error)) => return Ok(Err(error)),
                None => return Ok(Ok(false)),
            }
        }
        for (instance, row) in self.mesh_instances().iter().enumerate() {
            let result = control.run_unit(|| {
                if row.owner_node.0 == 0 || nodes.nodes.get(row.owner_node.0 as usize).is_none() {
                    return Err(GeometryRelationError::InstanceOwner {
                        instance,
                        owner: row.owner_node.0,
                        node_count: nodes.nodes.len(),
                    });
                }
                if self
                    .logical_meshes()
                    .get(row.logical_mesh.0 as usize)
                    .is_none()
                {
                    return Err(GeometryRelationError::InstanceMesh {
                        instance,
                        logical_mesh: row.logical_mesh.0,
                        logical_mesh_count: self.logical_meshes().len(),
                    });
                }
                Ok(())
            })?;
            match result {
                Some(Ok(())) => {}
                Some(Err(error)) => return Ok(Err(error)),
                None => return Ok(Ok(false)),
            }
        }
        Ok(Ok(true))
    }
}
