use crate::budget::product;
use crate::math::{
    add, cross, dot, is_finite, length, mul_scalar, normalize, orthonormal_frame, sub,
};

use super::super::planar_face;
use super::{
    FaceId, ModelError, Operation, PENDING, PolyMesh, SourceFace, UNSELECTED, Vec3D, Work, invalid,
    point, twin,
};

const PLANE_TOLERANCE: f64 = 1e-10;
const OFFSET_TOLERANCE: f64 = 1e-8;

#[derive(Clone, Copy)]
pub(super) struct Inset {
    origin: Vec3D,
    axes: [Vec3D; 3],
    distance: f64,
    depth: f64,
}

impl Inset {
    fn new(
        mesh: &PolyMesh,
        id: FaceId,
        distance: f64,
        depth: f64,
        work: &mut Work<'_>,
    ) -> Result<Self, ModelError> {
        let corners = &mesh.faces[id.0 as usize].corners;
        work.step(product(2, corners.len())?)?;
        let (normal, origin) = planar_face(mesh, id, work.control)?
            .ok_or_else(|| invalid("inset requires planar selected faces"))?;
        let edge = sub(point(mesh, corners[1].vertex), origin);
        let [v_axis, normal, u_axis] =
            orthonormal_frame(normal, edge).ok_or_else(|| invalid("degenerate inset plane"))?;
        Ok(Self {
            origin,
            axes: [u_axis, v_axis, normal],
            distance,
            depth,
        })
    }

    fn contains(
        self,
        mesh: &PolyMesh,
        id: FaceId,
        work: &mut Work<'_>,
    ) -> Result<bool, ModelError> {
        let normal = self.axes[2];
        for corner in &mesh.faces[id.0 as usize].corners {
            work.step(1)?;
            let offset = sub(point(mesh, corner.vertex), self.origin);
            if dot(normal, offset).abs() > length(offset) * PLANE_TOLERANCE {
                return Ok(false);
            }
        }
        let face_normal = mesh.face_normal_with(id, &mut || work.step(1))?;
        Ok(dot(face_normal, normal) > 0.0 && length(cross(face_normal, normal)) <= PLANE_TOLERANCE)
    }

    fn end(self, p: Vec3D, boundary: Option<[Vec3D; 2]>) -> Result<Vec3D, ModelError> {
        let Self {
            distance, depth, ..
        } = self;
        let [u, v, normal] = self.axes;
        let down = mul_scalar(normal, -depth);
        let Some([previous, next]) = boundary else {
            return Ok(realize(p, down)?.0);
        };
        let left = |edge| unit([-dot(edge, v), dot(edge, u), 0.0]);
        let [a, b] = [left(sub(p, previous))?, left(sub(next, p))?];
        let alignment = dot(a, b);
        let [x, y, _] = if alignment >= 0.0 {
            mul_scalar(add(a, b), distance / (1.0 + alignment))
        } else {
            // Solve both offset lines directly at acute corners, where their
            // nearly opposing unit normals lose precision in the bisector.
            let product = a[1] * b[0];
            let determinant = a[0].mul_add(b[1], -product) + (-a[1]).mul_add(b[0], product);
            let offset = distance / determinant;
            [offset * (b[1] - a[1]), offset * (a[0] - b[0]), 0.0]
        };
        let shift = add(down, add(mul_scalar(u, x), mul_scalar(v, y)));
        let (end, actual) = realize(p, shift)?;
        let projected = self.axes.map(|axis| dot(actual, axis));
        let depth_magnitude = if depth == 0.0 { distance } else { depth.abs() };
        require_offset(projected[2], -depth, depth_magnitude)?;
        for edge in [a, b] {
            require_offset(dot(projected, edge), distance, distance)?;
        }
        Ok(end)
    }
}

#[derive(Clone, Copy)]
pub(super) enum Motion {
    Inset(Inset),
    Extrude {
        // Keep the centroid relative to the seed to avoid early rounding.
        centroid: [Vec3D; 2],
        normal: Vec3D,
        distance: f64,
        scale: f64,
    },
}

impl Motion {
    pub(super) fn end(self, p: Vec3D, boundary: Option<[Vec3D; 2]>) -> Result<Vec3D, ModelError> {
        match self {
            Self::Inset(inset) => inset.end(p, boundary),
            Self::Extrude {
                centroid: [origin, center],
                normal,
                distance,
                scale,
            } => {
                let local = sub(p, origin);
                let dilate = mul_scalar(sub(local, center), scale - 1.0);
                let lift = mul_scalar(normal, distance);
                let shift = add(dilate, lift);
                let (end, actual) = realize(p, shift)?;
                if distance != 0.0 {
                    require_offset(dot(sub(actual, dilate), normal), distance, distance.abs())?;
                }
                let tangent = length(cross(dilate, normal));
                // A vertex at the centroid has no meaningful scale displacement.
                let centroid_roundoff =
                    8.0 * f64::EPSILON * length(local).max(length(center)) * (scale - 1.0).abs();
                if tangent > centroid_roundoff {
                    // Measure scale error in the cap plane independently of its lift.
                    let error = sub(sub(actual, lift), dilate);
                    require_offset(length(cross(error, normal)), 0.0, tangent)?;
                }
                Ok(end)
            }
        }
    }
}

fn unit(v: Vec3D) -> Result<Vec3D, ModelError> {
    normalize(v).ok_or_else(|| invalid("face operation has a degenerate direction"))
}

fn realize(p: Vec3D, shift: Vec3D) -> Result<(Vec3D, Vec3D), ModelError> {
    let end = add(p, shift);
    let actual = sub(end, p);
    require_offset(length(sub(actual, shift)), 0.0, length(shift))?;
    Ok((end, actual))
}

fn require_offset(actual: f64, expected: f64, magnitude: f64) -> Result<(), ModelError> {
    if !actual.is_finite() || (actual - expected).abs() > magnitude * OFFSET_TOLERANCE {
        return Err(invalid("face displacement cannot be resolved at a vertex"));
    }
    Ok(())
}

pub(super) struct Regions {
    pub labels: Vec<usize>,
    pub motions: Vec<Motion>,
    pub walls: usize,
}

pub(super) fn partition(
    mesh: &PolyMesh,
    selection: &[FaceId],
    prepared: &[SourceFace],
    operation: Operation,
    individual: bool,
    work: &mut Work<'_>,
) -> Result<Regions, ModelError> {
    let mut labels = work.vec(mesh.faces.len())?;
    labels.resize(mesh.faces.len(), UNSELECTED);
    let mut motions = work.vec(selection.len())?;
    let mut queue = work.vec(selection.len())?;
    let mut walls = 0;
    for &FaceId(id) in selection {
        work.step(1)?;
        labels[id as usize] = PENDING;
    }
    for &seed in selection {
        work.step(1)?;
        if labels[seed.0 as usize] != PENDING {
            continue;
        }
        let frame = match operation {
            Operation::Inset { distance, depth } => {
                Some(Inset::new(mesh, seed, distance, depth, work)?)
            }
            Operation::Extrude { .. } => None,
        };
        let label = motions.len();
        labels[seed.0 as usize] = label;
        queue.clear();
        queue.push(seed);
        let mut index = 0;
        let mut boundary = 0;
        while let Some(&FaceId(id)) = queue.get(index) {
            index += 1;
            for edge in prepared[id as usize].edges.clone() {
                work.step(1)?;
                let neighbor = mesh.half_edges()[twin(mesh, edge)].face;
                let owner = &mut labels[neighbor.0 as usize];
                if !individual && *owner == PENDING {
                    let coplanar = match frame {
                        Some(frame) => frame.contains(mesh, neighbor, work)?,
                        None => true,
                    };
                    if coplanar {
                        *owner = label;
                        queue.push(neighbor);
                    }
                }
                boundary += usize::from(*owner != label);
            }
        }
        if boundary == 0 {
            return Err(invalid("selected face region has no boundary"));
        }
        walls += boundary;
        motions.push(match operation {
            Operation::Inset { .. } => Motion::Inset(frame.expect("inset plane")),
            Operation::Extrude { distance, scale } => {
                let origin = point(mesh, mesh.faces[seed.0 as usize].corners[0].vertex);
                let (normal, center) = moments(mesh, &queue, prepared, origin, work)?;
                Motion::Extrude {
                    centroid: [origin, center],
                    normal,
                    distance,
                    scale,
                }
            }
        });
    }
    Ok(Regions {
        labels,
        motions,
        walls,
    })
}

fn moments(
    mesh: &PolyMesh,
    region: &[FaceId],
    prepared: &[SourceFace],
    origin: Vec3D,
    work: &mut Work<'_>,
) -> Result<(Vec3D, Vec3D), ModelError> {
    let mut normal = [0.0; 3];
    let mut center = [0.0; 3];
    let mut area = 0.0;
    // Sum the actual cap triangles so holes contribute neither area nor moment.
    for &FaceId(id) in region {
        let corners = &mesh.faces[id as usize].corners;
        for &triangle in &prepared[id as usize].triangles {
            work.step(1)?;
            let [a, b, c] = triangle.map(|i| point(mesh, corners[i].vertex));
            let vector = cross(sub(b, a), sub(c, a));
            let weight = length(vector);
            normal = add(normal, vector);
            area += weight;
            let centroid = [a, b, c].map(|p| mul_scalar(sub(p, origin), 1.0 / 3.0));
            let centroid = add(centroid[0], add(centroid[1], centroid[2]));
            center = add(center, mul_scalar(sub(centroid, center), weight / area));
        }
    }
    if !area.is_finite() || !is_finite(center) {
        return Err(invalid("extrusion has non-finite surface moments"));
    }
    Ok((unit(normal)?, center))
}
