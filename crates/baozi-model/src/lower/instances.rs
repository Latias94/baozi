use std::collections::{BTreeMap, btree_map::Entry};
use std::sync::Arc;

use baozi_core::MeshId;

use crate::budget::ModelLedger;
use crate::compile::{Evaluated, Shape};
use crate::error::ModelError;
use crate::material::MaterialSlotId;
use crate::math::{IDENTITY, Mat4D, Vec3D, canonical_float, sub};

#[derive(Default)]
pub(super) struct MeshCache {
    meshes: BTreeMap<MeshKey, MeshId>,
    translation_tolerances: BTreeMap<*const Evaluated, Vec3D>,
}

#[derive(PartialOrd, Ord, PartialEq, Eq)]
pub(super) struct MeshKey {
    // All placement Arcs remain alive while the lowerer uses this cache.
    source: *const Evaluated,
    material: Option<u32>,
    local: [[u64; 4]; 3],
    metric: [[u64; 4]; 3],
    actual: [[u64; 4]; 3],
}

impl MeshCache {
    pub(super) fn prepare(
        &mut self,
        value: &Arc<Evaluated>,
        material: Option<MaterialSlotId>,
        local: &mut Mat4D,
        metric: &mut Mat4D,
        actual: &mut Mat4D,
        ledger: &mut ModelLedger,
    ) -> Result<Option<MeshKey>, ModelError> {
        let source = Arc::as_ptr(value);
        let mut linear = *actual;
        for row in &mut linear[..3] {
            row[3] = 0.0;
        }
        if matches!(value.shape, Shape::Group(_) | Shape::External(_)) {
            return Ok(None);
        }
        if linear == IDENTITY && *local != value.mat {
            // Use the definition's translation when the offset carried by
            // the node already agrees with the authored offset to mesh precision.
            let tolerance = match self.translation_tolerances.entry(source) {
                Entry::Occupied(entry) => *entry.get(),
                Entry::Vacant(entry) => {
                    ledger.charge_buffer(1, size_of::<Vec3D>() + 48)?;
                    let bounds = match &value.shape {
                        Shape::Polygon(mesh, _) => {
                            ledger.charge_work(mesh.positions.len())?;
                            mesh.aabb()
                        }
                        Shape::Solid(solid) => solid.bounds(),
                        _ => unreachable!("assemblies do not have a shared mesh key"),
                    };
                    let extent = bounds.map_or([0.0; 3], |bounds| {
                        let bounds = bounds.transform(&value.mat);
                        sub(bounds.max, bounds.min)
                    });
                    *entry.insert(extent.map(|size| size * 8.0 * f64::from(f32::EPSILON)))
                }
            };
            if (0..3).all(|i| (local[i][3] - value.mat[i][3]).abs() <= tolerance[i]) {
                for (row, authored) in local.iter_mut().zip(&value.mat) {
                    row[3] = authored[3];
                }
            }
        }
        match &value.shape {
            Shape::Polygon(..) => {
                // Polygon normals and metric UVs use only the linear transforms.
                for row in &mut metric[..3] {
                    row[3] = 0.0;
                }
                *actual = linear;
            }
            Shape::Solid(_) if linear == IDENTITY => {
                // Reconstruct in the translated node's local frame. The world
                // translation contributes no change to face angles or UV scale.
                *metric = *local;
                *actual = IDENTITY;
            }
            _ => (),
        }
        let bits = |matrix: Mat4D| {
            std::array::from_fn(|axis| matrix[axis].map(|v| canonical_float(v).to_bits()))
        };
        Ok(Some(MeshKey {
            source,
            material: material.map(|slot| slot.0),
            local: bits(*local),
            metric: bits(*metric),
            actual: bits(*actual),
        }))
    }

    pub(super) fn get(&self, key: &MeshKey) -> Option<MeshId> {
        self.meshes.get(key).copied()
    }

    pub(super) fn insert(
        &mut self,
        key: MeshKey,
        mesh: MeshId,
        ledger: &mut ModelLedger,
    ) -> Result<(), ModelError> {
        ledger.charge_buffer(1, size_of::<(MeshKey, MeshId)>() + 32)?;
        self.meshes.insert(key, mesh);
        Ok(())
    }
}
