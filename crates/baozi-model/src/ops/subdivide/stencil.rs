use super::{SubdivisionScheme, invalid};
use crate::ModelError;
use crate::csg::CsgControl;
use crate::math::{Vec3D, add, cross, dot, length, mul_scalar, normalize, sub};
use crate::mesh::{EdgeId, Face, FaceId, PolyMesh, VertId};

pub(super) fn face_point(
    mesh: &PolyMesh,
    face: &Face,
    control: CsgControl<'_>,
) -> Result<Vec3D, ModelError> {
    let origin = mesh.positions[face.corners[0].vertex.0 as usize];
    let factor = 1.0 / face.corners.len() as f64;
    let mut mean = [0.0; 3];
    for corner in &face.corners[1..] {
        control.check()?;
        let offset = sub(mesh.positions[corner.vertex.0 as usize], origin);
        mean = add(mean, mul_scalar(offset, factor));
    }
    Ok(add(origin, mean))
}

pub(super) fn edge_point(
    mesh: &PolyMesh,
    id: EdgeId,
    scheme: SubdivisionScheme,
    face_points: &[Vec3D],
    sharpness: f64,
) -> Result<Vec3D, ModelError> {
    let [a, b] = mesh.edges()[id.0 as usize]
        .vertices
        .map(|v| mesh.positions[v.0 as usize]);
    let sharp = midpoint(a, b);
    if sharpness >= 1.0 {
        return Ok(sharp);
    }
    let pair = mesh.edge_pair(id)?;
    let smooth = match scheme {
        SubdivisionScheme::CatmullClark => {
            let [left, right] = pair.map(|edge| face_points[edge.face.0 as usize]);
            midpoint(sharp, midpoint(left, right))
        }
        SubdivisionScheme::Loop => {
            let [left, right] = pair.map(|edge| {
                let opposite = mesh.half_edges()[edge.next.0 as usize].destination;
                mesh.positions[opposite.0 as usize]
            });
            blend(sharp, midpoint(left, right), 0.25)
        }
    };
    Ok(blend(smooth, sharp, sharpness))
}

pub(super) fn vertex_point(
    mesh: &PolyMesh,
    index: usize,
    scheme: SubdivisionScheme,
    face_points: &[Vec3D],
    sharpness: &[f64],
    control: CsgControl<'_>,
) -> Result<Vec3D, ModelError> {
    let point = mesh.positions[index];
    let first = mesh.vertex_outgoing()[index].expect("validated vertex fan");
    let half_edges = mesh.half_edges();
    let mut outgoing = first;
    let mut valence = 0usize;
    let mut neighbors = [0.0; 3];
    let mut faces = [0.0; 3];
    let mut parent = SharpNeighbors::default();
    let mut child = SharpNeighbors::default();
    let mut transition_sum = 0.0;
    let mut transition_count = 0usize;
    loop {
        control.check()?;
        let edge = half_edges[outgoing.0 as usize];
        let neighbor = edge.destination;
        neighbors = add(neighbors, sub(mesh.positions[neighbor.0 as usize], point));
        if scheme == SubdivisionScheme::CatmullClark {
            faces = add(faces, sub(face_points[edge.face.0 as usize], point));
        }
        let weight = sharpness[edge.edge.0 as usize];
        if weight > 0.0 {
            parent.push(neighbor);
            if weight > 1.0 {
                child.push(neighbor);
            } else {
                transition_sum += weight;
                transition_count += 1;
            }
        }
        valence += 1;
        outgoing = half_edges[edge.twin.expect("validated edge").0 as usize].next;
        if outgoing == first {
            break;
        }
    }
    let n = valence as f64;
    let offset = match scheme {
        // 2 * avg(midpoints - P) is avg(neighbors - P).
        SubdivisionScheme::CatmullClark => mul_scalar(add(faces, neighbors), 1.0 / n / n),
        SubdivisionScheme::Loop => {
            let beta = if valence == 3 {
                3.0 / 16.0
            } else {
                3.0 / (8.0 * n)
            };
            mul_scalar(neighbors, beta)
        }
    };
    let smooth = add(point, offset);
    let child_point = child.evaluate(mesh, point, smooth);
    if parent.rule() == child.rule() {
        return Ok(child_point);
    }
    let weight = (transition_sum / transition_count as f64).clamp(0.0, 1.0);
    Ok(blend(
        child_point,
        parent.evaluate(mesh, point, smooth),
        weight,
    ))
}

#[derive(Default)]
struct SharpNeighbors {
    count: usize,
    neighbors: [Option<VertId>; 2],
}

#[derive(PartialEq, Eq)]
enum VertexRule {
    Smooth,
    Crease,
    Corner,
}

impl SharpNeighbors {
    fn push(&mut self, vertex: VertId) {
        if let Some(slot) = self.neighbors.get_mut(self.count) {
            *slot = Some(vertex);
        }
        self.count += 1;
    }

    fn rule(&self) -> VertexRule {
        match self.count {
            0 | 1 => VertexRule::Smooth,
            2 => VertexRule::Crease,
            _ => VertexRule::Corner,
        }
    }

    fn evaluate(&self, mesh: &PolyMesh, point: Vec3D, smooth: Vec3D) -> Vec3D {
        match self.rule() {
            VertexRule::Smooth => smooth,
            VertexRule::Crease => {
                let [a, b] = self
                    .neighbors
                    .map(|id| mesh.positions[id.expect("crease neighbor").0 as usize]);
                blend(point, midpoint(a, b), 0.25)
            }
            VertexRule::Corner => point,
        }
    }
}

pub(super) fn quad_triangles(mesh: &PolyMesh, face: FaceId) -> Result<[[u32; 3]; 2], ModelError> {
    let points: [Vec3D; 4] = std::array::from_fn(|i| {
        mesh.positions[mesh.faces[face.0 as usize].corners[i].vertex.0 as usize]
    });
    let normal = mesh.face_normal(face)?;
    let mut best = None;
    for triangles in [[[0, 1, 2], [0, 2, 3]], [[0, 1, 3], [1, 2, 3]]] {
        let [a, b] =
            triangles.map(|triangle| min_angle(triangle.map(|i| points[i as usize]), normal));
        if let Some((a, b)) = a.zip(b) {
            let score = a.min(b);
            if best.is_none_or(|(current, _)| score > current) {
                best = Some((score, triangles));
            }
        }
    }
    best.map(|(_, triangles)| triangles).ok_or_else(|| {
        invalid(format!(
            "subdivision face {} has no consistently wound quad diagonal",
            face.0
        ))
    })
}

fn min_angle(points: [Vec3D; 3], normal: Vec3D) -> Option<f64> {
    let [a, b, c] = points;
    let area = normalize(cross(sub(b, a), sub(c, a)))?;
    if dot(area, normal) <= 0.0 {
        return None;
    }
    let mut min = f64::INFINITY;
    for i in 0..3 {
        let u = normalize(sub(points[(i + 1) % 3], points[i]))?;
        let v = normalize(sub(points[(i + 2) % 3], points[i]))?;
        min = min.min(length(cross(u, v)).atan2(dot(u, v)));
    }
    (min > 0.0).then_some(min)
}

fn midpoint(a: Vec3D, b: Vec3D) -> Vec3D {
    std::array::from_fn(|i| a[i].midpoint(b[i]))
}

fn blend(a: Vec3D, b: Vec3D, t: f64) -> Vec3D {
    if t == 1.0 {
        b
    } else {
        add(a, mul_scalar(sub(b, a), t))
    }
}
