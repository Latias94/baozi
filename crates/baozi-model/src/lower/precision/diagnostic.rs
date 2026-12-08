use std::fmt::Display;

use crate::budget::{ModelLedger, product};
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::math::{Vec3D, is_finite};
use crate::mesh::{Corner, FaceId, PolyMesh};

use super::{Face, Vertex, collapse, rounded, same_winding, triangle_normal};

impl Face {
    pub(super) fn collapse(self, reason: impl Display) -> ModelError {
        collapse(format!(
            "primitive {}, face {}: {reason}",
            self.primitive, self.index
        ))
    }

    pub(super) fn collapse_at(
        self,
        reason: &str,
        triangle: [Vec3D; 3],
        meters_per_unit: f64,
    ) -> ModelError {
        self.collapse(format_args!(
            "{reason} at triangle vertices {:?} m",
            triangle.map(|point| in_meters(point, meters_per_unit)),
        ))
    }
}

impl Vertex {
    pub(super) fn collapse(&self, reason: impl Display) -> ModelError {
        collapse(format!(
            "primitive {}, vertex {}: {reason}",
            self.primitive, self.index
        ))
    }
}

pub(super) fn in_meters(point: Vec3D, meters_per_unit: f64) -> Vec3D {
    point.map(|coordinate| coordinate * meters_per_unit)
}

pub(super) fn triangle_failure(before: [Vec3D; 3], after: [Vec3D; 3]) -> Option<&'static str> {
    let original = triangle_normal(before);
    let delivered = triangle_normal(after);
    let [a, b, c] = after;
    if !after.into_iter().all(is_finite) {
        Some("triangle positions exceed representable range after f32 quantization")
    } else if same_winding(original, delivered) {
        None
    } else if a == b || b == c || c == a {
        Some("collapsed edge after f32 quantization")
    } else if delivered.is_none() {
        Some("triangle area or winding changed after f32 quantization (degenerate triangle)")
    } else if original.is_none() {
        Some("degenerate triangle before f32 quantization")
    } else {
        Some("triangle area or winding changed after f32 quantization (flipped winding)")
    }
}

pub(super) fn stable(points: [Vec3D; 3]) -> bool {
    let after = points.map(rounded);
    after.into_iter().all(is_finite)
        && same_winding(triangle_normal(points), triangle_normal(after))
}

pub(super) fn first_unstable_triangle(
    mesh: &PolyMesh,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
) -> Result<Option<(FaceId, [Vec3D; 3])>, ModelError> {
    for (index, face) in mesh.faces.iter().enumerate() {
        control.check()?;
        let id = FaceId(index as u32);
        let unstable = |corners: [Corner; 3]| {
            let points = corners.map(|corner| mesh.positions[corner.vertex.0 as usize]);
            (!stable(points)).then_some((id, points))
        };
        if face.corners.len() == 3 {
            ledger.charge_work(1)?;
            if let Some(triangle) =
                unstable(*face.corners.first_chunk::<3>().expect("three corners"))
            {
                return Ok(Some(triangle));
            }
        } else {
            let count = face.corners.len();
            ledger.charge_work(if mesh.has_tessellation(id) {
                count
            } else {
                product(count, count)?
            })?;
            for triangle in mesh.triangulate_face_with_control(id, control)? {
                control.check()?;
                if let Some(triangle) = unstable(triangle.map(|i| face.corners[i])) {
                    return Ok(Some(triangle));
                }
            }
        }
    }
    Ok(None)
}
