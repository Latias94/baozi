use std::cmp::Ordering::Equal;

use crate::ModelError;
use crate::budget::product;
use crate::material::{FaceMeta, PlanarUvBasis, UvScaleMode};
use crate::math::{Vec3D, add, cross, dot, length, mul_scalar, normalize, sub};
use crate::mesh::{Corner, FaceId, PolyMesh, VertId};

use super::geometry::{Geometry, Rail, tolerance, unit};
use super::{Work, invalid, polygon};

#[derive(Clone, Copy)]
pub(super) enum UvMap {
    Basis(PlanarUvBasis, UvScaleMode),
    Affine {
        origin: Vec3D,
        along: Vec3D,
        across: Vec3D,
        base: f64,
        tip: [f64; 2],
        samples: [[f64; 2]; 3],
    },
}

impl UvMap {
    pub(super) fn fit(
        source: &PolyMesh,
        seed: FaceId,
        normal: Vec3D,
        work: &mut Work<'_>,
    ) -> Result<Option<Self>, ModelError> {
        let face = &source.faces[seed.0 as usize];
        if let Some(basis) = face.meta.uv_basis {
            let mode = face.meta.uv_scale_mode;
            if mode == UvScaleMode::WorldTexelDensity {
                return Ok(Some(Self::Basis(basis, mode)));
            }
            let mut exact = true;
            for corner in &face.corners {
                work.step(1)?;
                if basis.project(source.positions[corner.vertex.0 as usize]) != corner.uv0 {
                    exact = false;
                    break;
                }
            }
            if exact {
                return Ok(Some(Self::Basis(basis, mode)));
            }
        }
        let first = face.corners[0];
        let origin = source.positions[first.vertex.0 as usize];
        let delta = |corner: Corner| sub(source.positions[corner.vertex.0 as usize], origin);
        let (mut second, mut span) = (first, 0.0);
        for &corner in &face.corners[1..] {
            work.step(1)?;
            let distance = length(delta(corner));
            if distance > span {
                (second, span) = (corner, distance);
            }
        }
        let Some(along) = normalize(delta(second)) else {
            return Ok(None);
        };
        let across = cross(normal, along);
        let (mut third, mut height) = (first, 0.0_f64);
        for &corner in &face.corners[1..] {
            work.step(1)?;
            let side = dot(delta(corner), across);
            if side.abs() > height.abs() {
                (third, height) = (corner, side);
            }
        }
        if height == 0.0 {
            return Ok(None);
        }
        let uv = Self::Affine {
            origin,
            along,
            across,
            base: dot(delta(second), along),
            tip: [dot(delta(third), along), height],
            samples: [first, second, third].map(|corner| corner.uv0.map(f64::from)),
        };
        Ok(uv.matches(source, &face.corners, work)?.then_some(uv))
    }

    pub(super) fn matches(
        &self,
        source: &PolyMesh,
        corners: &[Corner],
        work: &mut Work<'_>,
    ) -> Result<bool, ModelError> {
        if matches!(self, Self::Basis(_, UvScaleMode::WorldTexelDensity)) {
            return Ok(true);
        }
        for corner in corners {
            work.step(1)?;
            let expected = self.evaluate(source.positions[corner.vertex.0 as usize]);
            if !close_uv(expected, corner.uv0) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    fn evaluate(self, point: Vec3D) -> [f64; 2] {
        match self {
            Self::Basis(basis, _) => basis.project(point).map(f64::from),
            Self::Affine {
                origin,
                along,
                across,
                base,
                tip,
                samples,
            } => {
                let delta = sub(point, origin);
                let b = dot(delta, across) / tip[1];
                let a = (dot(delta, along) - b * tip[0]) / base;
                std::array::from_fn(|i| {
                    samples[0][i]
                        + a * (samples[1][i] - samples[0][i])
                        + b * (samples[2][i] - samples[0][i])
                })
            }
        }
    }
}

pub(super) fn uses_world_basis(meta: &FaceMeta) -> bool {
    meta.uv_scale_mode == UvScaleMode::WorldTexelDensity && meta.uv_basis.is_some()
}

pub(super) fn close_uv(expected: [f64; 2], actual: [f32; 2]) -> bool {
    (0..2).all(|i| (expected[i] - f64::from(actual[i])).abs() <= 1e-5)
}

fn triangulate(
    source: &PolyMesh,
    id: FaceId,
    work: &mut Work<'_>,
) -> Result<Vec<[usize; 3]>, ModelError> {
    let n = source.faces[id.0 as usize].corners.len();
    work.step(if source.has_tessellation(id) {
        n
    } else {
        product(n, n)?
    })?;
    work.ledger.charge_buffer(n, 384)?;
    source.triangulate_face_with_control(id, work.control)
}

pub(super) fn diagonals(
    source: &PolyMesh,
    id: FaceId,
    work: &mut Work<'_>,
) -> Result<Vec<[VertId; 2]>, ModelError> {
    let corners = &source.faces[id.0 as usize].corners;
    let n = corners.len();
    let triangles = triangulate(source, id, work)?;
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
    map: Option<UvMap>,
    preserve_source_corners: bool,
    triangles: Vec<[usize; 3]>,
    dropped_axis: usize,
}

impl<'a> Sampler<'a> {
    pub(super) fn meta(&self) -> &FaceMeta {
        &self.source.faces[self.id.0 as usize].meta
    }

    pub(super) fn new(
        source: &'a PolyMesh,
        id: FaceId,
        normal: Vec3D,
        validated: Option<UvMap>,
        work: &mut Work<'_>,
    ) -> Result<Self, ModelError> {
        let map = if validated.is_some() {
            validated
        } else {
            UvMap::fit(source, id, normal, work)?
        };
        let triangles = if map.is_none() {
            triangulate(source, id, work)?
        } else {
            Vec::new()
        };
        Ok(Self {
            source,
            id,
            map,
            preserve_source_corners: validated.is_none(),
            triangles,
            dropped_axis: polygon::projection(normal).0,
        })
    }

    pub(super) fn sample(
        &self,
        point: Vec3D,
        id: VertId,
        work: &mut Work<'_>,
    ) -> Result<[f32; 2], ModelError> {
        let face = &self.source.faces[self.id.0 as usize];
        if self.preserve_source_corners {
            for corner in &face.corners {
                work.step(1)?;
                if id == corner.vertex {
                    return Ok(corner.uv0);
                }
            }
        }
        if let Some(map) = self.map {
            return Ok(map.evaluate(point).map(|value| value as f32));
        }
        let axis = self.dropped_axis;
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        let orient = |points| PolyMesh::projected_orientation(points, axis);
        let area = |a, b, c| {
            let [d, e] = [sub(b, a), sub(c, a)];
            let product = d[v] * e[u];
            d[u].mul_add(e[v], -product) + (-d[v]).mul_add(e[u], product)
        };
        let mut nearest = None;
        for &triangle in &self.triangles {
            work.step(1)?;
            let corners = triangle.map(|i| face.corners[i]);
            let [a, b, c] = corners.map(|corner| self.source.positions[corner.vertex.0 as usize]);
            let winding = orient([a, b, c]);
            if winding == Equal {
                continue;
            }
            let edges = [[b, c], [c, a], [a, b]];
            let sides = edges.map(|[p, q]| orient([p, q, point]));
            let inside = sides
                .into_iter()
                .all(|side| side == winding || side == Equal);
            if inside && let Some(i) = sides.iter().position(|&side| side == Equal) {
                return Ok(self.sample_edge(
                    [corners[(i + 1) % 3], corners[(i + 2) % 3]],
                    point,
                    [u, v],
                ));
            }
            let triangle_area = area(a, b, c);
            if triangle_area == 0.0 || !triangle_area.is_finite() {
                if inside {
                    return Err(invalid(
                        "bevel retained UV triangle area is not representable",
                    ));
                }
                continue;
            }
            let interpolate = || {
                let weights = edges.map(|[p, q]| area(p, q, point) / triangle_area);
                std::array::from_fn(|i| {
                    corners
                        .iter()
                        .zip(weights)
                        .map(|(corner, weight)| weight * f64::from(corner.uv0[i]))
                        .sum::<f64>() as f32
                })
            };
            if inside {
                return Ok(interpolate());
            }
            let distance = edges
                .into_iter()
                .map(|[p, q]| {
                    let d = sub(q, p);
                    let e = sub(point, p);
                    let t = (dot(d, e) / dot(d, d)).clamp(0.0, 1.0);
                    let residual = sub(e, mul_scalar(d, t));
                    dot(residual, residual)
                })
                .fold(f64::INFINITY, f64::min);
            work.step(3)?;
            // Outside the source polygon, continue the nearest triangle's affine map.
            if nearest.is_none_or(|(best, _)| distance < best) {
                nearest = Some((distance, interpolate()));
            }
        }
        nearest
            .map(|(_, uv)| uv)
            .ok_or_else(|| invalid("bevel retained UVs have no usable source triangle"))
    }

    fn sample_edge(&self, mut corners: [Corner; 2], point: Vec3D, [u, v]: [usize; 2]) -> [f32; 2] {
        // Both adjacent triangles use the same ordered endpoints on a shared diagonal.
        if corners[0].vertex > corners[1].vertex {
            corners.swap(0, 1);
        }
        let [a, b] = corners.map(|c| self.source.positions[c.vertex.0 as usize]);
        let d = sub(b, a);
        let axis = if d[u].abs() >= d[v].abs() { u } else { v };
        let t = (point[axis] - a[axis]) / d[axis];
        std::array::from_fn(|i| {
            let [first, last] = corners.map(|c| f64::from(c.uv0[i]));
            first.mul_add(1.0 - t, last * t) as f32
        })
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

#[cfg(test)]
mod tests {
    use crate::csg::CsgControl;
    use crate::material::TagInterner;
    use crate::mesh::Face;
    use crate::{ModelBudget, ModelLedger};

    use super::*;

    #[test]
    fn stored_uv_tessellation_can_be_read_with_a_linear_work_budget() {
        let n = 96;
        let points = (0..n)
            .map(|i| {
                let angle = std::f64::consts::TAU * f64::from(i) / f64::from(n);
                [angle.cos(), angle.sin(), 0.0]
            })
            .collect();
        let face = Face {
            corners: (0..n)
                .map(|i| Corner {
                    vertex: VertId(i),
                    uv0: [if i == 0 { 1.0 } else { 0.0 }, 0.0],
                })
                .collect(),
            meta: FaceMeta::default(),
        };
        let mut mesh = PolyMesh::new(points, vec![face], TagInterner::default()).unwrap();
        let id = FaceId(0);
        mesh.set_face_tessellation(id, (1..n - 1).map(|i| [0, i, i + 1]).collect())
            .unwrap();
        let budget = ModelBudget {
            max_triangles: 1,
            ..ModelBudget::default()
        };
        let mut ledger = ModelLedger::new(&budget);
        let mut work = Work {
            ledger: &mut ledger,
            control: CsgControl::default(),
        };
        assert_eq!(
            diagonals(&mesh, id, &mut work).unwrap().len(),
            n as usize - 3
        );
        let sampler = Sampler::new(&mesh, id, [0., 0., 1.], None, &mut work).unwrap();
        // The last two vertices share a boundary edge with zero UV at both ends.
        let point = mul_scalar(
            add(
                mesh.positions[n as usize - 2],
                mesh.positions[n as usize - 1],
            ),
            0.5,
        );
        let uv = sampler.sample(point, VertId(n), &mut work).unwrap();
        assert!(uv[0].abs() < 1e-6);
    }
}
