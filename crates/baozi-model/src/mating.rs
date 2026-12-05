//! Finite mating patches in a scene node's local frame.

use baozi_core::{NodeId, Primitive};

use crate::budget::ModelLedger;
use crate::csg::CsgControl;
use crate::error::ModelError;
use crate::math::{
    Mat4D, Vec3D, add, cross, dot, length, mul_scalar, normalize, sub, transform_point,
};
use crate::socket::BuiltInAnchor;

/// A declared mating interface between two sets of mesh-bearing nodes.
///
/// This is assembly intent, not evidence that the delivered or animated geometry is in contact.
#[derive(Debug, Clone, PartialEq)]
pub struct MatingRelation {
    /// Mesh nodes in the target assembly, excluding the mounted child.
    pub target_leaf_nodes: Vec<NodeId>,
    /// Mesh nodes in the mounted child assembly.
    pub child_leaf_nodes: Vec<NodeId>,
    /// Node whose local coordinate frame defines this patch.
    pub reference_node: NodeId,
    /// Point on the target's mating plane in local meters.
    pub plane_point_local: [f64; 3],
    /// Geometric unit normal pointing out of the target.
    pub plane_normal_local: [f64; 3],
    /// First unit tangent axis.
    pub u_axis_local: [f64; 3],
    /// Second unit tangent axis.
    pub v_axis_local: [f64; 3],
    /// Lower tangent coordinates relative to the plane point.
    pub footprint_min_uv: [f64; 2],
    /// Upper tangent coordinates relative to the plane point.
    pub footprint_max_uv: [f64; 2],
    /// Signed authored separation in meters.
    pub expected_gap_meters: f64,
    /// Human-readable name for this declared interface.
    pub label: String,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct MatingPatch {
    pub(crate) point: Vec3D,
    pub(crate) normal: Option<Vec3D>,
    pub(crate) preferred: Vec3D,
    pub(crate) tangent: Vec3D,
    pub(crate) gap: f64,
}

pub(crate) fn anchor_normal(anchor: BuiltInAnchor) -> Option<Vec3D> {
    Some(match anchor {
        BuiltInAnchor::Center => return None,
        BuiltInAnchor::TopCenter | BuiltInAnchor::MaxY => [0.0, 1.0, 0.0],
        BuiltInAnchor::BottomCenter | BuiltInAnchor::MinY => [0.0, -1.0, 0.0],
        BuiltInAnchor::MaxX => [1.0, 0.0, 0.0],
        BuiltInAnchor::MinX => [-1.0, 0.0, 0.0],
        BuiltInAnchor::MaxZ => [0.0, 0.0, 1.0],
        BuiltInAnchor::MinZ => [0.0, 0.0, -1.0],
    })
}

pub(crate) struct SupportNormal {
    point: Vec3D,
    preferred: Vec3D,
    best: Option<(f64, Vec3D)>,
}

impl SupportNormal {
    pub(crate) fn new(point: Vec3D, preferred: Vec3D) -> Self {
        Self {
            point,
            preferred,
            best: None,
        }
    }

    pub(crate) fn consider(&mut self, triangle: [Vec3D; 3]) {
        let delta = triangle.map(|vertex| sub(vertex, self.point));
        let Some(normal) = normalize(cross(sub(delta[1], delta[0]), sub(delta[2], delta[0])))
        else {
            return;
        };
        let height = dot(normal, delta[0]);
        let projected = mul_scalar(normal, height);
        let distance = if contains_projected(delta, projected, normal, 1e-12) {
            height.abs()
        } else {
            (0..3)
                .map(|index| {
                    let start = delta[index];
                    let edge = sub(delta[(index + 1) % 3], start);
                    let norm = length(edge);
                    if norm == 0.0 {
                        return length(start);
                    }
                    let unit = mul_scalar(edge, 1.0 / norm);
                    length(add(
                        start,
                        mul_scalar(unit, (-dot(start, unit)).clamp(0.0, norm)),
                    ))
                })
                .fold(f64::INFINITY, f64::min)
        };
        if distance.is_finite()
            && self.best.is_none_or(|(best, direction)| {
                let tolerance = best.max(distance) * 1e-12;
                distance < best - tolerance
                    || ((distance - best).abs() <= tolerance
                        && dot(normal, self.preferred) > dot(direction, self.preferred))
            })
        {
            self.best = Some((distance, normal));
        }
    }

    pub(crate) fn normal(&self) -> Vec3D {
        self.best.map_or(self.preferred, |(_, normal)| normal)
    }
}

pub(crate) fn contains_projected(
    triangle: [Vec3D; 3],
    point: Vec3D,
    normal: Vec3D,
    relative_tol: f64,
) -> bool {
    let tolerance = relative_tol
        * (0..3)
            .map(|index| {
                let edge = length(sub(triangle[(index + 1) % 3], triangle[index]));
                edge * edge
            })
            .fold(0.0, f64::max);
    (0..3).all(|index| {
        let from = triangle[index];
        dot(
            cross(sub(triangle[(index + 1) % 3], from), sub(point, from)),
            normal,
        ) >= -tolerance
    })
}

pub(crate) fn visit_triangles(
    primitive: &Primitive,
    transform: &Mat4D,
    reverse: bool,
    ledger: &mut ModelLedger,
    control: CsgControl<'_>,
    mut visit: impl FnMut([Vec3D; 3]),
) -> Result<(), ModelError> {
    control.check()?;
    ledger.charge_work(primitive.face_count())?;
    for face in 0..primitive.face_count() {
        if face.is_multiple_of(256) {
            control.check()?;
        }
        if let Some(corners) = primitive.triangle_corners(face) {
            let mut points = corners.map(|corner| {
                let vertex = primitive
                    .indices
                    .as_ref()
                    .map_or(corner, |indices| indices[corner] as usize);
                transform_point(transform, primitive.positions.get_f64(vertex))
            });
            if reverse {
                points.swap(1, 2);
            }
            visit(points);
        }
    }
    Ok(())
}
