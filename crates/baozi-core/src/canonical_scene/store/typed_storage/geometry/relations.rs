//! Destination relations over actual retained geometry rows.
//!
//! Construction resolves each instance's node against the authored node table.
//! Material targets and instance mesh targets close against the built tables here.

use super::super::GeometryStorage;
use super::super::appearance::AppearanceRows;
use super::super::validation::TypedStorageValidationControl;
use super::error::GeometryAuthoringSemanticError;

impl GeometryStorage {
    pub(in crate::canonical_scene::store) fn validate_relations<
        C: TypedStorageValidationControl,
    >(
        &self,
        control: &mut C,
        appearance: &AppearanceRows,
    ) -> Result<Result<bool, GeometryAuthoringSemanticError>, C::Error> {
        let Ok(material_count) = u32::try_from(appearance.materials.len()) else {
            return Ok(Ok(false));
        };
        for (primitive, row) in self.primitives().iter().enumerate() {
            let result = control.run_unit(|| {
                if let Some(material) = row.material.effective()
                    && material >= material_count
                {
                    return Err(GeometryAuthoringSemanticError::MaterialOutOfRange {
                        primitive,
                        material,
                        appearance_material_count: material_count,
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
        let logical_mesh_count = self.logical_meshes().len();
        for (instance, row) in self.mesh_instances().iter().enumerate() {
            let result = control.run_unit(|| {
                let logical_mesh = row.logical_mesh.0;
                if logical_mesh as usize >= logical_mesh_count {
                    return Err(GeometryAuthoringSemanticError::InstanceMeshOutOfRange {
                        instance,
                        logical_mesh,
                        logical_mesh_count,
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
