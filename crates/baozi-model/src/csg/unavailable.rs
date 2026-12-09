use crate::NormalWeighting;
use crate::budget::ModelLedger;
use crate::error::{ModelError, ModelErrorKind};
use crate::material::MaterialSlotId;
use crate::math::{Mat4D, Vec3D};
use crate::mesh::PolyMesh;
use crate::socket::Aabb64;

use super::{BooleanOp, CsgControl, CsgEngineKind, ProvenanceTable, Surface};

/// Closed solid handle available when the `csg` feature is enabled.
#[derive(Debug, Clone)]
pub struct ManifoldSolid {
    provenance: ProvenanceTable,
}

impl ManifoldSolid {
    /// Requires the optional backend to import a closed polygon mesh.
    pub fn from_mesh(
        _mesh: &PolyMesh,
        _local_to_world: &Mat4D,
        _material_override: Option<MaterialSlotId>,
        _ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        control.check()?;
        Err(unavailable())
    }

    pub(crate) fn from_mesh_with_shading(
        mesh: &PolyMesh,
        local_to_world: &Mat4D,
        material_override: Option<MaterialSlotId>,
        _shading: (f64, NormalWeighting),
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        Self::from_mesh(mesh, local_to_world, material_override, ledger, control)
    }

    /// Requires the optional backend to transform a solid.
    pub fn transform(&self, _mat: &Mat4D) -> Result<Self, ModelError> {
        Err(unavailable())
    }

    /// Requires the optional backend to evaluate a Boolean.
    pub fn boolean(
        &self,
        _right: &Self,
        _op: BooleanOp,
        _engine: CsgEngineKind,
        _ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Self, ModelError> {
        control.check()?;
        Err(unavailable())
    }

    /// Returns the world-space bounds of the solid when available.
    pub fn bounds(&self) -> Option<Aabb64> {
        None
    }

    pub(crate) fn transformed_bounds(
        &self,
        _mat: &Mat4D,
        _control: CsgControl<'_>,
    ) -> Result<Option<Aabb64>, ModelError> {
        Err(unavailable())
    }

    /// Returns whether the solid has no triangles.
    pub fn is_empty(&self) -> bool {
        true
    }

    /// Returns the vertex and triangle counts of the solid.
    pub fn geometry_counts(&self) -> (usize, usize) {
        (0, 0)
    }

    /// Returns the source records for this solid.
    pub fn provenance(&self) -> &ProvenanceTable {
        &self.provenance
    }

    pub(crate) fn has_corner_normals(&self) -> bool {
        false
    }

    /// Applies one material slot to all runs of the solid.
    pub fn apply_material_override(&mut self, material: MaterialSlotId) {
        for record in self.provenance.runs.values_mut() {
            record.material_override = Some(material);
        }
    }

    pub(crate) fn stamp_origin(
        &mut self,
        _name: &str,
        _ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        control.check()?;
        Err(unavailable())
    }

    /// Requires the optional backend to recover a polygon mesh from a solid.
    pub fn to_poly_mesh(
        &self,
        _external_mat: &Mat4D,
        _ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<PolyMesh, ModelError> {
        control.check()?;
        Err(unavailable())
    }

    pub(crate) fn visit_raw_triangles(
        &self,
        _mat: &Mat4D,
        _ledger: &mut ModelLedger,
        control: CsgControl<'_>,
        _visit: impl FnMut([Vec3D; 3]),
    ) -> Result<(), ModelError> {
        control.check()?;
        Err(unavailable())
    }

    /// Requires the optional backend to reconstruct the solid's surface.
    pub fn reconstruct_surface(&self, _smooth_angle_deg: f64) -> Result<Surface, ModelError> {
        Err(unavailable())
    }

    /// Requires the optional backend to reconstruct the surface with the selected weighting.
    pub fn reconstruct_surface_with_weighting(
        &self,
        _smooth_angle_deg: f64,
        _weighting: NormalWeighting,
    ) -> Result<Surface, ModelError> {
        Err(unavailable())
    }

    pub(crate) fn reconstruct_surface_with_control(
        &self,
        smooth_angle_deg: f64,
        weighting: NormalWeighting,
        _ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<Surface, ModelError> {
        control.check()?;
        self.reconstruct_surface_with_weighting(smooth_angle_deg, weighting)
    }
}

fn unavailable() -> ModelError {
    ModelError::new(
        ModelErrorKind::CsgBackendUnavailable,
        "enable the `csg` feature to evaluate Booleans",
    )
}
