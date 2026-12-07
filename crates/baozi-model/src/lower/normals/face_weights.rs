use std::collections::BTreeMap;

use super::{checkpoint, find};
use crate::budget::{ModelLedger, product};
use crate::error::{ModelError, ModelErrorKind};
use crate::math::{Vec3D, add, length, mul_scalar, normalize};

type FaceKey = (u32, u32);

pub(super) struct FaceWeights<'a> {
    keys: &'a [FaceKey],
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct CornerKey {
    root: usize,
    face: FaceKey,
    triangle: usize,
}

impl<'a> FaceWeights<'a> {
    pub(super) fn prepay(
        keys: &'a [FaceKey],
        triangle_count: usize,
        ledger: &mut ModelLedger,
    ) -> Result<Self, ModelError> {
        if keys.len() != triangle_count {
            return Err(ModelError::new(
                ModelErrorKind::InvalidRecipe,
                "normal face keys must cover every triangle",
            ));
        }
        let count = product(3, triangle_count)?;
        ledger.charge_buffer(count, size_of::<CornerKey>() + size_of::<Vec3D>())?;
        ledger.charge_buffer(triangle_count, size_of::<(FaceKey, f64)>() + 64)?;
        let sort_cost = 1 + count.checked_ilog2().unwrap_or(0) as usize;
        ledger.charge_work(product(count, 3 * sort_cost + 6)?)?;
        Ok(Self { keys })
    }

    pub(super) fn accumulate(
        &self,
        sets: &mut [usize],
        area_vectors: &[Vec3D],
        normals: &[Vec3D],
        sums: &mut [Vec3D],
        check: &mut impl FnMut() -> Result<(), ModelError>,
    ) -> Result<(), ModelError> {
        let mut face_area = BTreeMap::<FaceKey, f64>::new();
        for (i, (&key, &area)) in self.keys.iter().zip(area_vectors).enumerate() {
            checkpoint(check, i)?;
            *face_area.entry(key).or_default() += length(area) * 0.5;
        }
        let mut corners = Vec::with_capacity(sets.len());
        for corner in 0..sets.len() {
            checkpoint(check, corner)?;
            corners.push(CornerKey {
                root: find(sets, corner),
                face: self.keys[corner / 3],
                triangle: corner / 3,
            });
        }
        check()?;
        corners.sort_unstable();
        check()?;
        for (i, fan) in corners.chunk_by(|a, b| a.root == b.root).enumerate() {
            checkpoint(check, i)?;
            let mut max_area: f64 = 0.0;
            for (j, use_) in fan.iter().enumerate() {
                checkpoint(check, j)?;
                max_area = max_area.max(face_area[&use_.face]);
            }
            let sum = &mut sums[fan[0].root];
            for group in fan.chunk_by(|a, b| a.face == b.face) {
                let mut local = [0.0; 3];
                for (j, use_) in group.iter().enumerate() {
                    checkpoint(check, j)?;
                    local = add(local, area_vectors[use_.triangle]);
                }
                let normal = normalize(local).unwrap_or(normals[group[0].triangle]);
                let relative_area = face_area[&group[0].face] / max_area;
                *sum = add(*sum, mul_scalar(normal, relative_area * relative_area));
            }
        }
        Ok(())
    }
}
