use crate::ModelError;
use crate::budget::product;
use crate::material::{FaceMeta, PlanarUvBasis, UvScaleMode};
use crate::math::{Vec3D, add, dot, length, mul_scalar, sub};
use crate::mesh::{FaceId, PolyMesh, VertId};

use super::geometry::{Geometry, Rail, tolerance, unit};
use super::{Work, invalid, polygon};

pub(super) fn diagonals(
    source: &PolyMesh,
    id: FaceId,
    work: &mut Work<'_>,
) -> Result<Vec<[VertId; 2]>, ModelError> {
    let corners = &source.faces[id.0 as usize].corners;
    let n = corners.len();
    work.step(product(n, n)?)?;
    work.ledger.charge_buffer(n, 384)?;
    let triangles = source.triangulate_face_with_control(id, work.control)?;
    let mut diagonals = work.vec(n - 3)?;
    for tri in triangles {
        work.step(1)?;
        for [&a, &b] in polygon::edges(&tri) {
            work.step(1)?;
            if a + 1 < b && !(a == 0 && b + 1 == n) {
                diagonals.push([corners[a].vertex, corners[b].vertex]);
            }
        }
    }
    Ok(diagonals)
}

pub(super) struct Sampler<'a> {
    source: &'a PolyMesh,
    id: FaceId,
    basis: Option<PlanarUvBasis>,
    triangles: Vec<[usize; 3]>,
    axes: (usize, usize),
}

impl<'a> Sampler<'a> {
    pub(super) fn meta(&self) -> &FaceMeta {
        &self.source.faces[self.id.0 as usize].meta
    }

    pub(super) fn new(
        source: &'a PolyMesh,
        id: FaceId,
        normal: Vec3D,
        work: &mut Work<'_>,
    ) -> Result<Self, ModelError> {
        let face = &source.faces[id.0 as usize];
        let mut basis = face.meta.uv_basis;
        if let Some(projection) = basis
            && face.meta.uv_scale_mode != UvScaleMode::WorldTexelDensity
        {
            for corner in &face.corners {
                work.step(1)?;
                if projection.project(source.positions[corner.vertex.0 as usize]) != corner.uv0 {
                    basis = None;
                    break;
                }
            }
        }
        let mut triangles = Vec::new();
        if basis.is_none() {
            let n = face.corners.len();
            work.step(product(n, n)?)?;
            work.ledger.charge_buffer(n, 384)?;
            triangles = source.triangulate_face_with_control(id, work.control)?;
        }
        let (_, u, v) = polygon::projection(normal);
        Ok(Self {
            source,
            id,
            basis,
            triangles,
            axes: (u, v),
        })
    }

    pub(super) fn sample(
        &self,
        point: Vec3D,
        id: VertId,
        work: &mut Work<'_>,
    ) -> Result<[f32; 2], ModelError> {
        let face = &self.source.faces[self.id.0 as usize];
        for corner in &face.corners {
            work.step(1)?;
            if id == corner.vertex {
                return Ok(corner.uv0);
            }
        }
        if let Some(basis) = self.basis {
            return Ok(basis.project(point));
        }
        let (u, v) = self.axes;
        let cross2 = |a: Vec3D, b: Vec3D| a[u] * b[v] - a[v] * b[u];
        let mut nearest = None;
        for &triangle in &self.triangles {
            work.step(1)?;
            let corners = triangle.map(|i| face.corners[i]);
            let [a, b, c] = corners.map(|corner| self.source.positions[corner.vertex.0 as usize]);
            let [b_a, c_a, p_a] = [b, c, point].map(|q| sub(q, a));
            let area = cross2(b_a, c_a);
            if area == 0.0 {
                continue;
            }
            let y = cross2(p_a, c_a) / area;
            let z = cross2(b_a, p_a) / area;
            let x = 1.0 - y - z;
            let uv = std::array::from_fn(|i| {
                (x * f64::from(corners[0].uv0[i])
                    + y * f64::from(corners[1].uv0[i])
                    + z * f64::from(corners[2].uv0[i])) as f32
            });
            if x >= -1e-12 && y >= -1e-12 && z >= -1e-12 {
                return Ok(uv);
            }
            let mut distance = f64::INFINITY;
            for (p, q) in [(a, b), (b, c), (c, a)] {
                work.step(1)?;
                let d = sub(q, p);
                let e = sub(point, p);
                let t = (dot(d, e) / dot(d, d)).clamp(0.0, 1.0);
                let du = e[u] - t * d[u];
                let dv = e[v] - t * d[v];
                distance = distance.min(du * du + dv * dv);
            }
            // Outside the source polygon, continue the nearest triangle's affine map.
            if nearest.is_none_or(|(best, _)| distance < best) {
                nearest = Some((distance, uv));
            }
        }
        nearest
            .map(|(_, uv)| uv)
            .ok_or_else(|| invalid("bevel retained UVs have no usable source triangle"))
    }
}

// The flat chamfer inherited its UV frame from the first cut intersection
// encountered in source face order. Use that corner when it survives trimming
// by other locally incident cuts.
pub(super) fn order_chamfer(
    geometry: &Geometry<'_>,
    rail: &Rail,
    ids: &mut [VertId],
    points: &[Vec3D],
    work: &mut Work<'_>,
) -> Result<(), ModelError> {
    if rail.angle < 0.0 {
        return Ok(());
    }
    let source = geometry.source;
    let half_edges = source.half_edges();
    let sides = rail.halves.map(|id| half_edges[id.0 as usize]);
    let [a, b] = sides.map(|h| geometry.supports.normals[h.face.0 as usize]);
    let normal = unit(add(a, b))?;
    let distance = -geometry.width * (rail.angle * 0.5).sin();
    let origin = source.positions[sides[0].origin.0 as usize];
    let eps = tolerance(rail.length.max(geometry.width));
    let mut first = None;
    for start in rail.halves {
        work.step(1)?;
        let mut current = start;
        loop {
            work.step(1)?;
            let h = half_edges[current.0 as usize];
            if first.is_none_or(|(face, _)| h.face < face) {
                let face = &source.faces[h.face.0 as usize];
                for [&a, &b] in polygon::edges(&face.corners) {
                    work.step(1)?;
                    let [p, q] = [a, b].map(|c| sub(source.positions[c.vertex.0 as usize], origin));
                    let [d, e] = [p, q].map(|point| dot(normal, point) - distance);
                    if d < -eps && e > eps || d > eps && e < -eps {
                        first = Some((h.face, add(p, mul_scalar(sub(q, p), d / (d - e)))));
                        break;
                    }
                }
            }
            current = half_edges[h.twin.expect("validated fan").0 as usize].next;
            if current == start {
                break;
            }
        }
    }
    if let Some((_, position)) = first {
        for (i, &id) in ids.iter().enumerate() {
            work.step(1)?;
            if length(sub(sub(points[id.0 as usize], origin), position)) <= eps {
                ids.rotate_left(i);
                break;
            }
        }
    }
    Ok(())
}
