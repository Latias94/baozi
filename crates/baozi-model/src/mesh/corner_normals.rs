use std::collections::{BTreeMap, btree_map::Entry};

use crate::ModelError;
use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::math::{Mat4D, normalize, transform_normal_from_inverse};

use super::{Face, FaceId, PolyMesh, VertId, non_manifold};

pub(super) type CornerNormals = BTreeMap<(FaceId, usize), (VertId, [f32; 3])>;

/// Sparse corner data staged while a modifier builds its output boundaries.
#[derive(Default)]
pub(crate) struct CornerNormalEdits(Vec<(FaceId, usize, [f32; 3])>);

impl CornerNormalEdits {
    pub(crate) fn push(
        &mut self,
        face: FaceId,
        corner: usize,
        normal: Option<[f32; 3]>,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        if let Some(normal) = normal {
            if self.0.len() == self.0.capacity() {
                let growth = self.0.len().max(4);
                ledger.charge_buffer(growth, size_of::<(FaceId, usize, [f32; 3])>())?;
                self.0
                    .try_reserve_exact(growth)
                    .map_err(|_| crate::budget::overflow())?;
            }
            self.0.push((face, corner, normal));
        }
        Ok(())
    }

    pub(crate) fn apply(
        self,
        target: &mut PolyMesh,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<(), ModelError> {
        target.corner_normals = self.build(&target.faces, ledger, control)?;
        Ok(())
    }

    pub(super) fn build(
        self,
        faces: &[Face],
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<CornerNormals, ModelError> {
        let mut normals = CornerNormals::new();
        let bytes = self.0.capacity() * size_of::<(FaceId, usize, [f32; 3])>();
        for (face, corner, normal) in self.0 {
            control.check()?;
            let vertex = faces[face.0 as usize].corners[corner].vertex;
            insert_billed(&mut normals, (face, corner), (vertex, normal), ledger)?;
        }
        ledger.release_memory(bytes);
        Ok(normals)
    }
}

fn insert_billed(
    normals: &mut CornerNormals,
    key: (FaceId, usize),
    value: (VertId, [f32; 3]),
    ledger: &mut ModelLedger,
) -> Result<(), ModelError> {
    ledger.charge_work(1 + normals.len().checked_ilog2().unwrap_or(0) as usize)?;
    match normals.entry(key) {
        Entry::Vacant(entry) => {
            ledger.charge_memory(64)?;
            entry.insert(value);
        }
        Entry::Occupied(mut entry) => {
            entry.insert(value);
        }
    }
    Ok(())
}

impl PolyMesh {
    /// Returns whether this mesh carries any authored shading normals.
    pub fn has_corner_normals(&self) -> bool {
        !self.corner_normals.is_empty()
    }

    /// Returns the override for a face-local corner, if one was authored.
    pub fn corner_normal(&self, face: FaceId, corner: usize) -> Option<[f32; 3]> {
        let &(vertex, normal) = self.corner_normals.get(&(face, corner))?;
        (self.faces.get(face.0 as usize)?.corners.get(corner)?.vertex == vertex).then_some(normal)
    }

    /// Sets a face-local shading normal. The vector must be finite and nonzero;
    /// its direction is normalized before storage.
    pub fn set_corner_normal(
        &mut self,
        face: FaceId,
        corner: usize,
        normal: [f32; 3],
    ) -> Result<(), ModelError> {
        let boundary = self.face(face)?;
        self.ensure_attribute_boundary(face, boundary, "corner-normal", &mut || Ok(()))?;
        let vertex = boundary
            .corners
            .get(corner)
            .ok_or_else(|| non_manifold(format!("face {} has no corner {corner}", face.0)))?
            .vertex;
        let normal = normalize(normal.map(f64::from))
            .ok_or_else(|| non_manifold("corner normal must be finite and nonzero"))?;
        self.corner_normals
            .insert((face, corner), (vertex, normal.map(|v| v as f32)));
        Ok(())
    }

    /// Removes all shading overrides on a face before editing its corner order.
    pub fn clear_corner_normals(&mut self, face: FaceId) {
        self.corner_normals.retain(|&(id, _), _| id != face);
    }

    pub(crate) fn face_has_corner_normals(&self, face: FaceId) -> bool {
        self.face_corner_normals(face).next().is_some()
    }

    pub(crate) fn has_partial_corner_normals(
        &self,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
    ) -> Result<bool, ModelError> {
        ledger.charge_work(self.corner_normals.len())?;
        let mut corners = self.corner_normals.keys().peekable();
        while let Some(&(id, _)) = corners.next() {
            control.check()?;
            let mut count = 1_usize;
            while corners.next_if(|(face, _)| *face == id).is_some() {
                count += 1;
                if count.is_multiple_of(256) {
                    control.check()?;
                }
            }
            if count != self.faces[id.0 as usize].corners.len() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    pub(crate) fn face_corner_normals(
        &self,
        face: FaceId,
    ) -> impl Iterator<Item = (usize, [f32; 3])> + '_ {
        self.corner_normals
            .range((face, 0)..=(face, usize::MAX))
            .map(|(&(_, corner), &(_, normal))| (corner, normal))
    }

    pub(crate) fn charge_corner_normal_copy(
        &self,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        ledger.charge_buffer(self.corner_normals.len(), 64)?;
        ledger.charge_work(self.corner_normals.len())
    }

    pub(crate) fn insert_corner_normal(
        &mut self,
        face: FaceId,
        corner: usize,
        normal: [f32; 3],
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        let vertex = self.faces[face.0 as usize].corners[corner].vertex;
        insert_billed(
            &mut self.corner_normals,
            (face, corner),
            (vertex, normal),
            ledger,
        )
    }

    pub(crate) fn map_corner_normals(
        &mut self,
        ledger: &mut ModelLedger,
        control: CsgControl<'_>,
        mut map: impl FnMut(VertId, [f32; 3]) -> Result<[f32; 3], ModelError>,
    ) -> Result<(), ModelError> {
        ledger.charge_work(self.corner_normals.len())?;
        for (vertex, normal) in self.corner_normals.values_mut() {
            control.check()?;
            *normal = map(*vertex, *normal)?;
        }
        Ok(())
    }

    pub(super) fn ensure_corner_normal_boundaries(&self) -> Result<(), ModelError> {
        let mut previous = None;
        for &(id, _) in self.corner_normals.keys() {
            if previous != Some(id) {
                self.ensure_attribute_boundary(
                    id,
                    self.face(id)?,
                    "corner-normal",
                    &mut || Ok(()),
                )?;
                previous = Some(id);
            }
        }
        Ok(())
    }

    pub(super) fn placed_corner_normals(
        &self,
        inverse: &Mat4D,
        reflected: bool,
    ) -> Result<CornerNormals, ModelError> {
        self.corner_normals
            .iter()
            .map(|(&(face, corner), &(vertex, normal))| {
                let corner = if reflected {
                    self.faces[face.0 as usize].corners.len() - 1 - corner
                } else {
                    corner
                };
                let normal = transform_normal_from_inverse(inverse, normal.map(f64::from))
                    .ok_or_else(|| {
                        ModelError::singular_transform("invalid transformed corner normal")
                    })?;
                Ok(((face, corner), (vertex, normal.map(|v| v as f32))))
            })
            .collect()
    }
}
